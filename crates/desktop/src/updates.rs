//! Update UI; transport and package verification live in services.
use crate::{
    locale::{t, tr},
    operation_log::{Kind, Phase, Record},
};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, StyledExt, WindowExt,
    button::{Button, ButtonVariants},
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use turbodbn_services::updates::{
    self as service, Check, Download, PackageKind, Progress, Release,
};

const CHECK_INTERVAL: i64 = 3600;
const REMINDER_INTERVAL: i64 = 86400;
const MAX_REMINDERS: u8 = 3;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    last_check: Option<i64>,
    skipped: Option<String>,
    reminder_version: Option<String>,
    reminder_count: u8,
    remind_after: Option<i64>,
}
impl Preferences {
    fn load() -> Result<Self, String> {
        let path = crate::preferences::Preferences::path().map_err(|_| "updates.error.disk")?;
        crate::app_store::load(
            &path.with_file_name("updates-state.json"),
            "updates",
            4096,
            |_| true,
        )
    }
    fn save(&self) -> Result<(), String> {
        let path = crate::preferences::Preferences::path().map_err(|_| "updates.error.disk")?;
        crate::app_store::save(&path, "updates", self, 4096)
    }
    fn due(&self, now: i64) -> bool {
        self.last_check
            .is_none_or(|last| now < last || now.saturating_sub(last) >= CHECK_INTERVAL)
    }
    fn reserve_reminder(&mut self, version: &str, now: i64) -> bool {
        if self.skipped.as_deref() == Some(version) {
            return false;
        }
        if self.reminder_version.as_deref() != Some(version) {
            self.reminder_version = Some(version.to_string());
            self.reminder_count = 0;
            self.remind_after = None;
        }
        if self.reminder_count >= MAX_REMINDERS || self.remind_after.is_some_and(|at| now < at) {
            return false;
        }
        self.reminder_count += 1;
        self.remind_after = Some(now.saturating_add(REMINDER_INTERVAL));
        true
    }
}
#[derive(Clone)]
pub struct Install(pub Download, pub bool);
pub struct UpdateView {
    preferences: Preferences,
    release: Option<Release>,
    download: Option<Download>,
    checking: bool,
    preferences_loaded: bool,
    reminder_visible: bool,
    downloading: bool,
    progress: Option<Progress>,
    restart: bool,
    rate: f64,
    sample: Option<(Instant, u64)>,
    status: SharedString,
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
    preference_save: Option<Task<()>>,
    polling: Option<Task<()>>,
    output: Option<Entity<crate::chat::AiLog>>,
}
impl EventEmitter<Install> for UpdateView {}
impl UpdateView {
    pub fn new(output: Option<Entity<crate::chat::AiLog>>, cx: &mut Context<Self>) -> Self {
        Self {
            preferences: Preferences::default(),
            release: None,
            download: None,
            checking: false,
            preferences_loaded: false,
            reminder_visible: false,
            downloading: false,
            progress: None,
            restart: true,
            rate: 0.,
            sample: None,
            status: t(cx, "updates.status.idle"),
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
            preference_save: None,
            polling: None,
            output,
        }
    }
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check(true, window, cx);
        if self.polling.is_some() {
            return;
        }
        self.polling = Some(cx.spawn_in(window, async move |owner, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(60))
                    .await;
                if owner
                    .update_in(cx, |this, window, cx| this.check(true, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check(false, window, cx);
    }
    fn install_checked(&mut self, download: Download, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking || self.downloading {
            return;
        }
        self.checking = true;
        let restart = self.restart;
        let work = cx
            .background_executor()
            .spawn(async { service::latest(env!("CARGO_PKG_VERSION")) });
        self.task = Some(cx.spawn_in(window, async move |owner, cx| {
            let result = work.await;
            let _ = owner.update_in(cx, |this, window, cx| {
                this.checking = false;
                match result {
                    Ok(Check::Available(release))
                        if service::installer_version(
                            download
                                .path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or_default(),
                        ) == service::installer_version(&format!(
                            "TurboDBNote-{}-windows-x64-setup.exe",
                            release.tag_name
                        )) =>
                    {
                        window.close_dialog(cx);
                        cx.emit(Install(download, restart));
                    }
                    Ok(Check::Available(release)) => {
                        this.release = Some(release);
                        let owner = cx.entity().downgrade();
                        window.open_dialog(cx, move |dialog, _, cx| {
                            let install_owner = owner.clone();
                            let download_owner = owner.clone();
                            let package = download.clone();
                            dialog
                                .title(t(cx, "updates.title"))
                                .child(t(cx, "updates.newer_downloaded"))
                                .child(
                                    crate::feedback::actions()
                                        .child(crate::feedback::close_button(cx))
                                        .child(
                                            Button::new("install-downloaded")
                                                .label(t(cx, "updates.install_downloaded"))
                                                .on_click(move |_, window, cx| {
                                                    window.close_dialog(cx);
                                                    let _ = install_owner.update(cx, |_, cx| {
                                                        window.close_dialog(cx);
                                                        cx.emit(Install(package.clone(), restart));
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("download-newest")
                                                .primary()
                                                .label(t(cx, "updates.download_newest"))
                                                .on_click(move |_, window, cx| {
                                                    window.close_dialog(cx);
                                                    let _ =
                                                        download_owner.update(cx, |this, cx| {
                                                            this.download = None;
                                                            this.start_download(window, cx);
                                                        });
                                                }),
                                        ),
                                )
                        });
                    }
                    Ok(_) => {
                        this.status = t(cx, "updates.error.version_invalid");
                        crate::feedback::error(this.status.clone(), cx);
                    }
                    Err(error) => {
                        this.status = t(cx, "updates.recheck_failed");
                        let detail = format!(
                            "Message: {}\nStage: update-install-recheck\nApp: {}\nDiagnostic: {}",
                            this.status,
                            env!("CARGO_PKG_VERSION"),
                            error
                        );
                        crate::feedback::action_error(
                            this.status.clone(),
                            t(cx, "export.error.details"),
                            move |window, cx| {
                                let detail = detail.clone();
                                window.open_dialog(cx, move |dialog, _, cx| {
                                    let copy = detail.clone();
                                    dialog
                                        .title(t(cx, "export.error.details"))
                                        .child(detail.clone())
                                        .child(
                                            crate::feedback::actions()
                                                .child(crate::feedback::close_button(cx))
                                                .child(
                                                    Button::new("copy-update-detail")
                                                        .icon(IconName::Copy)
                                                        .label(t(cx, "feedback.copy"))
                                                        .on_click(move |_, _, cx| {
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    copy.clone(),
                                                                ),
                                                            )
                                                        }),
                                                ),
                                        )
                                });
                            },
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title(t(cx, "updates.title"))
                .w(px(600.))
                .child(view.clone())
        });
    }
    pub(crate) fn log(
        &self,
        task: uuid::Uuid,
        phase: Phase,
        started: Instant,
        bytes: u64,
        failure: &'static str,
        cx: &mut Context<Self>,
    ) {
        if let Some(output) = &self.output {
            let mut record = Record::new(task, Kind::Update, phase);
            record.elapsed_ms = started.elapsed().as_millis() as u64;
            record.bytes = bytes;
            record.failure = failure;
            output.update(cx, |output, cx| output.operation(record, cx));
        }
    }
    pub fn available_version(&self) -> Option<&str> {
        self.release
            .as_ref()
            .map(|release| release.tag_name.as_str())
    }

    pub fn reminder_version(&self) -> Option<&str> {
        if self.reminder_visible {
            self.available_version()
        } else {
            None
        }
    }

    pub fn view_available(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_reminder(cx);
        self.show(window, cx);
    }

    pub fn dismiss_reminder(&mut self, cx: &mut Context<Self>) {
        self.reminder_visible = false;
        cx.notify();
    }

    pub fn render_reminder(&self, owner: Entity<Self>, cx: &App) -> Option<Div> {
        let version = self.reminder_version()?;
        let later = owner.clone();
        let close = owner.clone();
        let skip = owner.clone();
        Some(
            div()
                .absolute()
                .right_4()
                .bottom_8()
                .w(px(410.))
                .max_w_full()
                .v_flex()
                .gap_2()
                .p_3()
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .rounded_lg()
                .shadow_md()
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            Icon::new(IconName::ArrowDown).text_color(cx.theme().accent_foreground),
                        )
                        .child(div().flex_1().font_semibold().child(tr(
                            cx,
                            "updates.status.available",
                            &[("version", version)],
                        )))
                        .child(
                            Button::new("dismiss-update-reminder")
                                .ghost()
                                .icon(IconName::Close)
                                .tooltip(t(cx, "feedback.close"))
                                .on_click(move |_, _, cx| {
                                    close.update(cx, |view, cx| view.dismiss_reminder(cx))
                                }),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t(cx, "updates.reminder.message")),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("skip-reminder")
                                .ghost()
                                .label(t(cx, "updates.action.skip"))
                                .disabled(self.checking || self.downloading)
                                .on_click(move |_, _, cx| {
                                    skip.update(cx, |view, cx| view.skip_reminder(cx))
                                }),
                        )
                        .child(
                            Button::new("snooze-update")
                                .ghost()
                                .label(t(cx, "updates.reminder.tomorrow"))
                                .disabled(self.checking || self.downloading)
                                .on_click(move |_, _, cx| {
                                    later.update(cx, |view, cx| view.snooze_reminder(cx))
                                }),
                        )
                        .child(
                            Button::new("view-update-reminder")
                                .primary()
                                .label(t(cx, "updates.action.view"))
                                .on_click(move |_, window, cx| {
                                    owner.update(cx, |view, cx| view.view_available(window, cx))
                                }),
                        ),
                ),
        )
    }

    pub fn check(&mut self, automatic: bool, window: &mut Window, cx: &mut Context<Self>) {
        if automatic
            && self.preferences_loaded
            && !self.preferences.due(chrono::Utc::now().timestamp())
        {
            return;
        }
        if self.checking || self.downloading {
            if !automatic {
                self.show(window, cx);
            }
            return;
        }
        self.checking = true;
        turbodbn_diagnostics::track(turbodbn_diagnostics::Event::UpdateChecked);
        self.status = t(cx, "common.status.loading");
        if !automatic {
            self.show(window, cx);
        }
        let id = uuid::Uuid::new_v4();
        let started = Instant::now();
        self.log(id, Phase::Started, started, 0, "-", cx);
        let pending_save = self.preference_save.take();
        let work = cx.background_executor().spawn(async move {
            if let Some(pending_save) = pending_save {
                pending_save.await;
            }
            let mut preferences = Preferences::load()?;
            let now = chrono::Utc::now().timestamp();
            if automatic && !preferences.due(now) {
                return Ok((preferences, None, false, false));
            }
            let result = service::latest(env!("CARGO_PKG_VERSION"));
            preferences.last_check = Some(now);
            let remind = automatic
                && matches!(&result, Ok(Check::Available(release))
                if preferences.reserve_reminder(&release.tag_name, now));
            let saved = preferences.save().is_ok();
            Ok::<_, String>((preferences, Some(result), saved, remind))
        });
        self.task = Some(cx.spawn_in(window, async move |owner, cx| {
            let result = work.await;
            let _ = owner.update_in(cx, |this, _, cx| {
                this.checking = false;
                match result {
                    Ok((preferences, None, _, _)) => {
                        this.preferences_loaded = true;
                        this.preferences = preferences;
                        if this.release.is_none() {
                            this.status = t(cx, "updates.status.idle");
                        }
                        this.log(id, Phase::Succeeded, started, 0, "-", cx);
                    }
                    Ok((preferences, Some(result), saved, remind)) => {
                        this.preferences_loaded = true;
                        this.preferences = preferences;
                        this.log(
                            id,
                            if result.is_ok() {
                                Phase::Succeeded
                            } else {
                                Phase::Failed
                            },
                            started,
                            0,
                            if result.is_ok() { "-" } else { "update_check" },
                            cx,
                        );
                        if !saved {
                            crate::feedback::error(t(cx, "updates.error.preferences"), cx);
                        }
                        match result {
                            Ok(Check::Available(release)) => {
                                if this
                                    .release
                                    .as_ref()
                                    .is_none_or(|old| old.tag_name != release.tag_name)
                                {
                                    this.download = None;
                                    this.progress = None;
                                }
                                this.status = tr(
                                    cx,
                                    "updates.status.available",
                                    &[("version", &release.tag_name)],
                                );
                                this.release = Some(release);
                                this.reminder_visible = (this.reminder_visible
                                    || (saved && remind))
                                    && automatic
                                    && this.preferences.skipped.as_deref()
                                        != this.available_version();
                            }
                            Ok(Check::Current) => {
                                this.release = None;
                                this.reminder_visible = false;
                                this.download = None;
                                this.status = tr(
                                    cx,
                                    "updates.status.current",
                                    &[("version", env!("CARGO_PKG_VERSION"))],
                                );
                                if !automatic {
                                    crate::feedback::success(this.status.clone(), cx);
                                }
                            }
                            Ok(Check::NoRelease) => {
                                this.release = None;
                                this.reminder_visible = false;
                                this.download = None;
                                this.status = t(cx, "updates.status.no_release");
                            }
                            Err(error) => {
                                this.status = crate::locale::message(cx, &error);
                                if !automatic {
                                    crate::feedback::error(this.status.clone(), cx);
                                }
                            }
                        }
                    }
                    Err(_) => {
                        this.log(id, Phase::Failed, started, 0, "update_preferences", cx);
                        this.status = t(cx, "updates.error.preferences");
                        if !automatic {
                            crate::feedback::error(this.status.clone(), cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skip_reminder(cx);
        window.close_dialog(cx);
    }
    fn snooze_reminder(&mut self, cx: &mut Context<Self>) {
        self.preferences.remind_after = Some(
            chrono::Utc::now()
                .timestamp()
                .saturating_add(REMINDER_INTERVAL),
        );
        self.dismiss_reminder(cx);
        self.save_preferences(cx);
    }

    fn skip_reminder(&mut self, cx: &mut Context<Self>) {
        self.dismiss_reminder(cx);
        self.preferences.skipped = self
            .release
            .as_ref()
            .map(|release| release.tag_name.clone());
        self.save_preferences(cx);
    }

    fn save_preferences(&mut self, cx: &mut Context<Self>) {
        let pending = self.preference_save.take();
        let preferences = self.preferences.clone();
        let work = cx.background_executor().spawn(async move {
            if let Some(pending) = pending {
                pending.await;
            }
            preferences.save()
        });
        self.preference_save = Some(cx.spawn(async move |_, cx| {
            if work.await.is_err() {
                let _ =
                    cx.update(|cx| crate::feedback::error(t(cx, "updates.error.preferences"), cx));
            }
        }));
    }
    fn start_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.downloading || self.checking {
            return;
        }
        let Some(release) = self.release.clone() else {
            return;
        };
        let kind = package_kind();
        let Some(kind) = kind else {
            self.status = t(cx, "updates.error.platform");
            cx.notify();
            return;
        };
        self.downloading = true;
        self.download = None;
        self.progress = None;
        self.rate = 0.;
        self.sample = None;
        self.status = t(cx, "updates.status.downloading");
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let id = uuid::Uuid::new_v4();
        let started = Instant::now();
        self.log(id, Phase::Started, started, 0, "-", cx);
        let (sender, receiver) = async_channel::bounded(4);
        let work = cx.background_executor().spawn(async move {
            // Revalidate at download time: a long-lived notification must not pin an old release.
            let release = match service::latest(env!("CARGO_PKG_VERSION")) {
                Ok(Check::Available(latest)) => latest,
                Ok(_) => {
                    drop(sender);
                    return (release, Err("updates.error.version_invalid".into()));
                }
                Err(error) => {
                    drop(sender);
                    return (release, Err(error));
                }
            };
            let result = dirs::cache_dir()
                .ok_or_else(|| "updates.error.disk".to_string())
                .and_then(|root| {
                    service::download(
                        &release,
                        kind,
                        &root.join("TurboDbNote/updates").join(&release.tag_name),
                        &cancel,
                        |progress| {
                            let _ = sender.try_send(progress);
                        },
                    )
                });
            drop(sender);
            (release, result)
        });
        self.task = Some(cx.spawn_in(window, async move |owner, cx| {
            while let Ok(progress) = receiver.recv().await {
                if owner
                    .update(cx, |this, cx| {
                        if !progress.verifying {
                            if let Some((when, bytes)) = this.sample {
                                let elapsed = when.elapsed().as_secs_f64();
                                if elapsed >= 0.2 {
                                    let rate =
                                        progress.bytes.saturating_sub(bytes) as f64 / elapsed;
                                    this.rate = if this.rate == 0. {
                                        rate
                                    } else {
                                        this.rate * 0.7 + rate * 0.3
                                    };
                                    this.sample = Some((Instant::now(), progress.bytes));
                                }
                            } else {
                                this.sample = Some((Instant::now(), progress.bytes));
                            }
                        }
                        this.progress = Some(progress);
                        this.log(id, Phase::Progress, started, progress.bytes, "-", cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let (release, result) = work.await;
            let _ = owner.update_in(cx, |this, _, cx| {
                this.downloading = false;
                let bytes = this.progress.map_or(0, |progress| progress.bytes);
                match result {
                    Ok(download) => {
                        this.release = Some(release);
                        this.log(id, Phase::Succeeded, started, download.bytes, "-", cx);
                        this.download = Some(download);
                        this.status = t(cx, "updates.status.ready");
                        crate::feedback::success(this.status.clone(), cx);
                    }
                    Err(error) => {
                        let cancelled = error == "updates.status.cancelled";
                        this.log(
                            id,
                            if cancelled {
                                Phase::Cancelled
                            } else {
                                Phase::Failed
                            },
                            started,
                            bytes,
                            if cancelled { "-" } else { "update_download" },
                            cx,
                        );
                        this.status = crate::locale::message(cx, &error);
                        if !cancelled {
                            crate::feedback::error(this.status.clone(), cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
impl Drop for UpdateView {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Render for UpdateView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.checking || self.downloading;
        let version = self
            .release
            .as_ref()
            .map(|release| release.tag_name.clone())
            .unwrap_or_default();
        let url = self
            .release
            .as_ref()
            .map(|release| release.html_url.clone())
            .unwrap_or_else(|| service::RELEASES.into());
        let notes: String = self
            .release
            .as_ref()
            .and_then(|release| release.body.as_deref())
            .unwrap_or_default()
            .chars()
            .take(8000)
            .collect();
        div()
            .v_flex()
            .gap_3()
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .child(Icon::new(IconName::Info))
                    .child(self.status.clone()),
            )
            .when(!version.is_empty(), |el| {
                el.child(tr(
                    cx,
                    "updates.version",
                    &[("current", env!("CARGO_PKG_VERSION")), ("latest", &version)],
                ))
            })
            .when(!notes.is_empty(), |el| {
                el.child(
                    div()
                        .id("update-notes")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .whitespace_normal()
                        .text_color(cx.theme().muted_foreground)
                        .child(notes),
                )
            })
            .when(self.downloading, |el| {
                let status = if self.cancel.load(Ordering::Relaxed) {
                    t(cx, "updates.status.cancelling")
                } else if let Some(progress) = self.progress {
                    if progress.verifying {
                        tr(
                            cx,
                            "updates.verify_progress",
                            &[(
                                "percent",
                                &format!(
                                    "{:.0}",
                                    progress.bytes as f64 * 100. / progress.total.max(1) as f64
                                ),
                            )],
                        )
                    } else {
                        tr(
                            cx,
                            "updates.progress",
                            &[
                                (
                                    "percent",
                                    &format!(
                                        "{:.0}",
                                        progress.bytes as f64 * 100. / progress.total.max(1) as f64
                                    ),
                                ),
                                (
                                    "downloaded",
                                    &format!("{:.1}", progress.bytes as f64 / 1048576.),
                                ),
                                ("total", &format!("{:.1}", progress.total as f64 / 1048576.)),
                            ],
                        )
                    }
                } else {
                    t(cx, "updates.status.downloading")
                };
                let percent = self
                    .progress
                    .map_or(0., |p| p.bytes as f32 * 100. / p.total.max(1) as f32);
                el.child(gpui_component::progress::Progress::new().value(percent))
                    .child(status)
                    .when(
                        self.rate > 0. && self.progress.is_some_and(|p| !p.verifying),
                        |el| {
                            let remaining = self
                                .progress
                                .map_or(0., |p| p.total.saturating_sub(p.bytes) as f64 / self.rate);
                            el.child(tr(
                                cx,
                                "updates.transfer_rate",
                                &[
                                    ("speed", &format!("{:.1}", self.rate / 1048576.)),
                                    ("seconds", &format!("{:.0}", remaining)),
                                ],
                            ))
                        },
                    )
            })
            .when(self.download.is_some(), |el| {
                el.child(t(
                    cx,
                    if self
                        .download
                        .as_ref()
                        .is_some_and(|download| download.kind == PackageKind::WindowsInstaller)
                    {
                        "updates.install.description"
                    } else {
                        "updates.manual.description"
                    },
                ))
            })
            .when(
                self.download
                    .as_ref()
                    .is_some_and(|d| d.kind == PackageKind::WindowsInstaller),
                |el| {
                    el.child(
                        gpui_component::checkbox::Checkbox::new("restart-after-update")
                            .label(t(cx, "updates.restart"))
                            .checked(self.restart)
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.restart = *checked;
                                cx.notify();
                            })),
                    )
                },
            )
            .child(
                crate::feedback::actions()
                    .flex_wrap()
                    .child(crate::feedback::close_button(cx).label(t(cx, "updates.action.later")))
                    .when(
                        self.release.is_some() && !busy && self.download.is_none(),
                        |el| {
                            el.child(
                                Button::new("skip-update")
                                    .icon(IconName::Close)
                                    .label(t(cx, "updates.action.skip"))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.skip(window, cx)),
                                    ),
                            )
                        },
                    )
                    .child(
                        Button::new("update-release-page")
                            .icon(IconName::ExternalLink)
                            .label(t(cx, "updates.action.notes"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .when(self.release.is_none(), |el| {
                        el.child(
                            Button::new("retry-update-check")
                                .icon(crate::assets::refresh_icon())
                                .label(t(cx, "help.action.check_updates"))
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.check(false, window, cx)
                                    }),
                                ),
                        )
                    })
                    .when(self.downloading, |el| {
                        el.child(
                            Button::new("cancel-update-download")
                                .icon(IconName::Close)
                                .label(t(cx, "updates.action.cancel"))
                                .disabled(self.cancel.load(Ordering::Relaxed))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel.store(true, Ordering::Relaxed);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(
                        self.release.is_some() && !busy && self.download.is_none(),
                        |el| {
                            el.child(
                                Button::new("download-update")
                                    .primary()
                                    .icon(IconName::ArrowDown)
                                    .label(t(cx, "updates.action.download"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_download(window, cx)
                                    })),
                            )
                        },
                    )
                    .when_some(self.download.clone(), |el, download| {
                        let path = download.path.clone();
                        el.child(
                            Button::new("reveal-update")
                                .icon(IconName::FolderOpen)
                                .label(t(cx, "updates.action.folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&path)),
                        )
                        .when(
                            download.kind == PackageKind::WindowsInstaller,
                            |el| {
                                el.child(
                                    Button::new("install-update")
                                        .primary()
                                        .icon(IconName::ArrowDown)
                                        .label(t(
                                            cx,
                                            if self.restart {
                                                "updates.action.install_restart"
                                            } else {
                                                "updates.action.install"
                                            },
                                        ))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.install_checked(download.clone(), window, cx);
                                        })),
                                )
                            },
                        )
                    }),
            )
    }
}
fn package_kind() -> Option<PackageKind> {
    if std::env::consts::ARCH != "x86_64" {
        return None;
    }
    match std::env::consts::OS {
        "windows" => Some(if installed() {
            PackageKind::WindowsInstaller
        } else {
            PackageKind::WindowsPortable
        }),
        "linux" => Some(PackageKind::Linux),
        _ => None,
    }
}
fn installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|path| path.to_path_buf()))
        .is_some_and(|directory| {
            !directory.join("portable.flag").exists() && directory.join("unins000.exe").is_file()
        })
}

#[cfg(target_os = "windows")]
pub fn launch_installer_helper(
    download: &Download,
    restart: bool,
    language: String,
) -> Result<std::process::Child, String> {
    use service::{InstallEvent, InstallRequest};
    use std::{
        io::{BufRead, Read, Write},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::Duration,
    };
    if download.kind != PackageKind::WindowsInstaller
        || download
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(service::installer_version)
            .is_none()
    {
        return Err("updates.error.package_identity".into());
    }
    let application = std::env::current_exe().map_err(|_| "updates.error.target")?;
    let source = application.with_file_name("turbodbnote-update-helper.exe");
    let root = dirs::cache_dir()
        .ok_or("updates.error.disk")?
        .join("TurboDbNote/update-helper");
    std::fs::create_dir_all(&root).map_err(|_| "updates.error.disk")?;
    let staging = root.join(env!("CARGO_PKG_VERSION"));
    std::fs::create_dir_all(&staging).map_err(|_| "updates.error.disk")?;
    let executable = staging.join("turbodbnote-update-helper.exe");
    let cancel = AtomicBool::new(false);
    let hash = turbodbn_services::driver_packages::hash(&source, &cancel)
        .map_err(|_| "updates.error.helper_missing")?;
    std::fs::copy(&source, &executable).map_err(|_| "updates.error.disk")?;
    service::verify(&executable, &hash, &cancel)?;
    let mut child = Command::new(&executable)
        .creation_flags(0x08000000)
        .current_dir(&staging)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "updates.error.helper_start")?;
    let request = InstallRequest {
        path: download.path.clone(),
        sha256: download.sha256.clone(),
        parent: std::process::id(),
        application,
        restart,
        language,
    };
    let result = (|| {
        let bytes = serde_json::to_vec(&request).map_err(|_| "updates.error.install")?;
        child
            .stdin
            .take()
            .ok_or("updates.error.helper_start")?
            .write_all(&bytes)
            .map_err(|_| "updates.error.helper_start")?;
        let stdout = child.stdout.take().ok_or("updates.error.helper_start")?;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let result = (&mut reader).take(4097).read_line(&mut line);
                if !matches!(result, Ok(1..=4096)) {
                    let _ = sender.send(Err("updates.error.helper_start".to_string()));
                    break;
                }
                match serde_json::from_str::<InstallEvent>(&line) {
                    Ok(InstallEvent::Progress { .. }) => {}
                    Ok(InstallEvent::Ready) => {
                        let _ = sender.send(Ok(()));
                    }
                    Ok(InstallEvent::Failed(key)) => {
                        let _ = sender.send(Err(key));
                        break;
                    }
                    Err(_) => {
                        let _ = sender.send(Err("updates.error.helper_start".to_string()));
                        break;
                    }
                }
            }
        });
        receiver
            .recv_timeout(Duration::from_secs(120))
            .map_err(|_| "updates.error.helper_start".to_string())?
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result.map(|()| child)
}
#[cfg(not(target_os = "windows"))]
pub fn launch_installer_helper(
    _: &Download,
    _: bool,
    _: String,
) -> Result<std::process::Child, String> {
    Err("updates.error.platform".into())
}

#[cfg(test)]
mod tests {
    use super::Preferences;
    #[test]
    fn automatic_checks_are_throttled_and_clock_rollback_recovers() {
        let prefs = Preferences {
            last_check: Some(100000),
            skipped: Some("v0.2.0".into()),
            ..Preferences::default()
        };
        assert!(!prefs.due(100001));
        assert!(!prefs.due(103599));
        assert!(prefs.due(103600));
        assert!(prefs.due(99999));
        assert!(Preferences::default().due(100000));
    }
    #[test]
    fn version_reminders_are_capped_and_skips_are_version_specific() {
        let mut prefs = Preferences::default();
        assert!(prefs.reserve_reminder("v0.2.0", 100));
        assert!(!prefs.reserve_reminder("v0.2.0", 101));
        assert!(prefs.reserve_reminder("v0.2.0", 86_500));
        assert!(prefs.reserve_reminder("v0.2.0", 172_900));
        assert!(!prefs.reserve_reminder("v0.2.0", 259_300));
        let stored = serde_json::to_string(&prefs).unwrap();
        let mut prefs: Preferences = serde_json::from_str(&stored).unwrap();
        assert!(!prefs.reserve_reminder("v0.2.0", 345_700));
        prefs.skipped = Some("v0.3.0".into());
        assert!(!prefs.reserve_reminder("v0.3.0", 345_700));
        assert!(prefs.reserve_reminder("v0.4.0", 345_700));
    }
    #[test]
    fn update_preferences_use_an_independent_sqlite_namespace() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("connections.db");
        let prefs = Preferences {
            last_check: Some(100000),
            skipped: Some("v0.2.0".into()),
            ..Preferences::default()
        };
        crate::app_store::save(&file, "updates", &prefs, 4096).unwrap();
        let loaded: Preferences = crate::app_store::load(
            &dir.path().join("updates-state.json"),
            "updates",
            4096,
            |_| true,
        )
        .unwrap();
        assert_eq!(loaded.last_check, prefs.last_check);
        assert_eq!(loaded.skipped, prefs.skipped);
        assert!(!dir.path().join("updates-state.json").exists());
        let db = rusqlite::Connection::open(&file).unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM connections", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute(
            "UPDATE app_documents SET version=2 WHERE name='updates'",
            [],
        )
        .unwrap();
        assert!(crate::app_store::save(&file, "updates", &prefs, 4096).is_err());
    }
}
