use super::*;
use crate::transfer::{
    self, Contents, Control, Endpoint, Event as TransferEvent, Job, Mode, Options, Preview,
    Progress, WriteMode,
};
use gpui_component::Sizable;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Connection {
    pub(crate) profile: Profile,
    baseline: Profile,
    cached: Option<String>,
    credential: Option<Uuid>,
    store: PathBuf,
    pub(crate) generation: u64,
}
impl Connection {
    pub(crate) fn database_label(&self) -> String {
        if self.profile.is_file_database() {
            std::path::Path::new(&self.profile.sqlite_path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            self.profile.database.clone()
        }
    }
    pub(crate) fn endpoint(&self, database: String) -> Result<Endpoint, String> {
        let password = if let Some(value) = &self.cached {
            value.clone()
        } else if let Some(id) = self.credential {
            connection_store::read_password(&self.store, id)?
                .ok_or("保存的凭据已不存在，请重新连接后再执行任务")?
        } else {
            String::new()
        };
        let mut profile = self.profile.resolve_timeouts();
        profile.database = database;
        Ok(Endpoint { profile, password })
    }
}
pub(crate) type RestoreReview = (
    Option<turbodbn_core::notebook::RestoreOptions>,
    std::rc::Rc<dyn Fn(turbodbn_core::notebook::RestoreOptions, &mut App)>,
);
#[derive(PartialEq, Eq)]
struct UpsertCheck {
    source: usize,
    target: usize,
    source_db: String,
    target_db: String,
    tables: Vec<String>,
    schema: Option<transfer::SchemaMode>,
}

struct TransferView {
    owner: WeakEntity<DatabaseView>,
    mode: Mode,
    export_flow: bool,
    source_charset: String,
    collation: Entity<InputState>,
    target_databases: Vec<String>,
    source_databases: Vec<String>,
    source_catalog_task: Option<Task<()>>,
    source_catalog_sequence: usize,
    catalog_sequence: usize,
    permissions: transfer::ReadPermissions,
    target_catalog_task: Option<Task<()>>,
    log_id: Uuid,
    log_started: std::time::Instant,
    log_progress: std::time::Instant,
    choices: Vec<Connection>,
    source: usize,
    target: usize,
    source_db: Entity<InputState>,
    target_db: Entity<InputState>,
    file: Entity<InputState>,
    preview: Preview,
    catalog: Vec<transfer::ObjectChoice>,
    catalog_task: Option<Task<()>>,
    catalog_control: Arc<Control>,
    catalog_error: bool,
    catalog_notice: String,
    folded_objects: std::collections::HashSet<String>,
    options: Options,
    batch: Entity<InputState>,
    table_filter: Entity<InputState>,
    data_table: Entity<InputState>,
    restore_database: Entity<InputState>,
    restore_new: bool,
    restore_triggers: bool,
    restore_definer: bool,
    restore_review: Option<RestoreReview>,
    dialog_scroll: ScrollHandle,
    sample_scroll: ScrollHandle,
    sample_table: Option<String>,
    sample_failed: bool,
    custom_sync: bool,
    upsert_check: Option<UpsertCheck>,
    upsert_result: Option<Result<Vec<(String, transfer::UpsertIssue)>, ()>>,
    upsert_control: Arc<Control>,
    upsert_details: bool,
    preview_file: Option<Arc<tempfile::NamedTempFile>>,
    schema: bool,
    data: bool,
    reviewed: Option<String>,
    confirm_after_preview: bool,
    confirm_window: Option<AnyWindowHandle>,
    running: bool,
    previewing: bool,
    progress: Progress,
    result: Option<Result<(), String>>,
    control: Arc<Control>,
    task: Option<Task<()>>,
    subscriptions: Vec<Subscription>,
}
impl Drop for TransferView {
    fn drop(&mut self) {
        self.control.cancel();
        self.catalog_control.cancel();
        self.upsert_control.cancel();
    }
}
impl DatabaseView {
    pub(crate) fn saved_connection(&self, id: Uuid, cx: &App) -> Result<Connection, String> {
        let p = self
            .profiles
            .iter()
            .find(|p| p.id == id)
            .ok_or("连接已移除，请重新选择已保存连接")?;
        Ok(Connection {
            baseline: p.clone(),
            profile: {
                let mut profile = self
                    .info
                    .get(&id)
                    .map(|info| mysql::detected_profile(p.clone(), &info.version))
                    .unwrap_or_else(|| p.clone());
                if (mysql::uses_legacy(&profile) || profile.driver == mysql::Driver::Auto)
                    && profile.legacy_library.is_empty()
                    && let Some(path) = self.drivers.read(cx).path()
                {
                    profile.legacy_library = path.display().to_string();
                }
                profile
            },
            cached: self
                .temporary_passwords
                .get(&p.id)
                .and_then(|secret| secret.value_for(p)),
            credential: self.history.get(&p.id).and_then(|h| h.credential_id),
            store: self.file.clone(),
            generation: self.generation.get(&p.id).copied().unwrap_or_default(),
        })
    }
    pub(crate) fn connection_snapshot_current(&self, snapshot: &Connection) -> bool {
        self.generation
            .get(&snapshot.profile.id)
            .copied()
            .unwrap_or_default()
            == snapshot.generation
            && self.profiles.iter().any(|p| p == &snapshot.baseline)
    }

    pub(super) fn transfer_dialog(
        &mut self,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, database)) = self.selected_database.clone() else {
            return;
        };
        self.transfer_file_dialog(mode, id, database, None, window, cx);
    }
    pub(crate) fn transfer_file_dialog(
        &mut self,
        mode: Mode,
        id: Uuid,
        database: String,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_transfer((mode, id, database, file), None, window, cx);
    }
    pub(crate) fn transfer_restore_dialog(
        &mut self,
        id: Uuid,
        database: String,
        file: PathBuf,
        review: RestoreReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_transfer(
            (Mode::ImportFile, id, database, Some(file)),
            Some(review),
            window,
            cx,
        );
    }
    fn open_transfer(
        &mut self,
        request: (Mode, Uuid, String, Option<PathBuf>),
        review: Option<RestoreReview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mode, id, database, file) = request;
        let Some(profile) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        if profile.driver_id == "doris"
            || !matches!(
                profile.kind,
                DatabaseKind::MySql
                    | DatabaseKind::PostgreSql
                    | DatabaseKind::Sqlite
                    | DatabaseKind::ClickHouse
            )
        {
            feedback::error(crate::locale::t(cx, "transfer.unsupported"), cx);
            return;
        }
        let mut choices = self
            .profiles
            .iter()
            .filter(|p| p.kind == profile.kind)
            .filter_map(|p| self.saved_connection(p.id, cx).ok())
            .collect::<Vec<_>>();
        if matches!(
            mode,
            Mode::Export | Mode::ImportFile | Mode::Copy | Mode::ImportConnection
        ) {
            let directory = transfer::mysql_export_client_directory()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            for choice in &mut choices {
                choice.profile.export_client_directory = directory.clone();
            }
        }
        let current = choices.iter().position(|p| p.profile.id == id).unwrap_or(0);
        let owner = cx.entity().downgrade();
        let view =
            cx.new(|cx| TransferView::new(mode, choices, current, database, owner, window, cx));
        if let Some(file) = file {
            view.update(cx, |view, cx| {
                view.file.update(cx, |input, cx| {
                    input.set_value(file.display().to_string(), window, cx)
                })
            });
        }
        if let Some(review) = review {
            view.update(cx, |view, cx| {
                if let Some(options) = &review.0 {
                    view.restore_new = true;
                    view.schema = true;
                    view.data = options.data;
                    view.restore_triggers = options.triggers;
                    view.restore_definer = options.current_definer;
                    view.restore_database.update(cx, |input, cx| {
                        input.set_value(options.database.clone(), window, cx)
                    });
                }
                view.restore_review = Some(review);
            });
        }
        let observer = std::rc::Rc::new(cx.observe(&view, |_, _, cx| cx.refresh_windows()));
        window.open_dialog(cx, move |dialog, window, cx| {
            let _keep = &observer;
            let running = view.read(cx).running;
            let buttons = view.clone();
            dialog
                .title(crate::locale::t(cx, "transfer.title"))
                .w((window.viewport_size().width - px(32.)).clamp(px(320.), px(920.)))
                .overlay_closable(false)
                .close_button(!running)
                .keyboard(!running)
                .child(view.clone())
                .footer(move |_, _, _, cx| {
                    let running = buttons.read(cx).running;
                    let disabled = running
                        || buttons.read(cx).previewing
                        || buttons.read(cx).catalog_task.is_some()
                        || buttons.read(cx).upsert_blocked(cx)
                        || (buttons.read(cx).schema
                            && buttons
                                .read(cx)
                                .permissions
                                .blocks(&buttons.read(cx).options))
                        || buttons.read(cx).result.is_some();
                    let cancel = buttons.clone();
                    let start = buttons.clone();
                    vec![
                        feedback::footer_actions()
                            .child(
                                Button::new("close-transfer")
                                    .icon(IconName::Close)
                                    .label(crate::locale::t(
                                        cx,
                                        if running {
                                            "transfer.cancel"
                                        } else {
                                            "feedback.close"
                                        },
                                    ))
                                    .on_click(move |_, window, cx| {
                                        if cancel.read(cx).running {
                                            cancel.read(cx).control.cancel();
                                            cx.refresh_windows();
                                        } else {
                                            window.close_dialog(cx);
                                        }
                                    }),
                            )
                            .child(
                                Button::new("execute-transfer")
                                    .primary()
                                    .icon(IconName::Check)
                                    .label(crate::locale::t(cx, "transfer.execute"))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        start.update(cx, |this, cx| this.confirm(window, cx));
                                    }),
                            ),
                    ]
                })
        });
    }
}
impl TransferView {
    fn error_summary(&self, error: &str, cx: &App) -> String {
        let mut summary = crate::locale::message(
            cx,
            if error.starts_with("export.builtin.failed") {
                "export.builtin.failed"
            } else if error.starts_with("transfer.native.failed") {
                "transfer.native.failed"
            } else {
                error
            },
        )
        .to_string();
        for choice in &self.choices {
            if let Some(secret) = &choice.cached
                && !secret.is_empty()
            {
                summary = summary.replace(secret, "***");
            }
        }
        summary
    }
    fn diagnostic_text(&self, error: &str, stage: &str, cx: &App) -> String {
        let summary = self.error_summary(error, cx);
        let code = crate::operation_log::failure_class(error);
        format!(
            "Message: {}\nTask: {}\nApp: {}\nStage: {}\nElapsed ms: {}\nCategory: {:?}\nDiagnostic: {}",
            summary,
            self.log_id,
            env!("CARGO_PKG_VERSION"),
            stage,
            self.log_started.elapsed().as_millis(),
            code,
            if error.starts_with("export.") || error.starts_with("transfer.native.") {
                error
            } else {
                "transfer.failed"
            }
        )
    }
    fn export_error(&self, error: &str, stage: &str, cx: &mut Context<Self>) {
        let summary = self.error_summary(error, cx);
        let detail = self.diagnostic_text(error, stage, cx);
        feedback::action_error(
            summary.into(),
            crate::locale::t(cx, "export.error.details"),
            move |window, cx| {
                let text = detail.clone();
                window.open_dialog(cx, move |dialog, _, cx| {
                    let text = text.clone();
                    dialog
                        .title(crate::locale::t(cx, "export.error.details"))
                        .child(text.clone())
                        .footer(move |_, _, _, cx| {
                            let text = text.clone();
                            vec![
                                feedback::actions()
                                    .child(feedback::close_button(cx))
                                    .child(
                                        gpui_component::button::Button::new("copy-export-error")
                                            .label(crate::locale::t(cx, "feedback.copy"))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    text.clone(),
                                                ))
                                            }),
                                    )
                                    .into_any_element(),
                            ]
                        })
                });
            },
            cx,
        );
    }

    fn new(
        mode: Mode,
        choices: Vec<Connection>,
        current: usize,
        database: String,
        owner: WeakEntity<DatabaseView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = if mode == Mode::ImportConnection {
            choices
                .iter()
                .enumerate()
                .find(|(index, _)| *index != current)
                .map(|(index, _)| index)
                .unwrap_or(current)
        } else {
            current
        };
        let source_database = if source == current {
            database.clone()
        } else {
            choices[source].database_label()
        };
        let source_kind = choices[source].profile.kind;
        let legacy_source = mysql::uses_legacy(&choices[source].profile);
        let source_db = cx.new(|cx| InputState::new(window, cx).default_value(source_database));
        let target = if mode == Mode::Copy {
            if choices[current].profile.kind == DatabaseKind::Sqlite {
                String::new()
            } else {
                format!("{database}_copy")
            }
        } else {
            database
        };
        let target_db = cx.new(|cx| InputState::new(window, cx).default_value(target));
        let file = cx.new(|cx| InputState::new(window, cx));
        let batch = cx.new(|cx| InputState::new(window, cx).default_value("1000"));
        let restore_database = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::locale::t(cx, "restore.database"))
        });
        let data_table = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::locale::t(cx, "clickhouse.transfer.target_table"))
        });
        let table_filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::locale::t(cx, "transfer.filter_objects"))
        });
        let collation = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::locale::t(cx, "transfer.collation_default"))
        });
        let mut subscriptions = [
            source_db.clone(),
            target_db.clone(),
            file.clone(),
            batch.clone(),
            collation.clone(),
            data_table.clone(),
            restore_database.clone(),
        ]
        .into_iter()
        .map(|input| {
            cx.subscribe(&input, |this, _, event, cx| {
                if matches!(event, gpui_component::input::InputEvent::Change) {
                    this.reviewed = None;
                    this.result = None;
                    cx.notify();
                }
            })
        })
        .collect::<Vec<_>>();
        subscriptions.push(cx.observe(&table_filter, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(&source_db, |this, _, event, cx| {
            if matches!(event, gpui_component::input::InputEvent::Change) {
                this.options.tables = None;
                this.sample_table = None;
                this.preview = Preview::default();
                this.load_catalog(cx);
            }
        }));
        cx.defer_in(window, |this, _, cx| {
            this.load_catalog(cx);
            if this.mode != Mode::ImportFile {
                this.load_source_databases(cx);
            }
            if this.mode == Mode::ImportConnection
                && this.choices[this.target].profile.kind != DatabaseKind::Sqlite
            {
                this.load_target_databases(cx);
            }
        });
        let mut view = Self {
            owner,
            mode,
            export_flow: mode == Mode::Export,
            source_charset: String::new(),
            target_databases: Vec::new(),
            source_databases: Vec::new(),
            source_catalog_task: None,
            source_catalog_sequence: 0,
            catalog_sequence: 0,
            permissions: transfer::ReadPermissions::default(),
            target_catalog_task: None,
            collation,
            log_id: Uuid::new_v4(),
            log_started: std::time::Instant::now(),
            log_progress: std::time::Instant::now(),
            choices,
            source,
            target: current,
            source_db,
            target_db,
            file,
            preview: Preview::default(),
            catalog: vec![],
            catalog_task: None,
            catalog_control: Arc::default(),
            catalog_error: false,
            catalog_notice: String::new(),
            folded_objects: ["table", "view", "trigger", "routine", "event"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            options: Options {
                views: (mode == Mode::Export && !legacy_source)
                    || source_kind != DatabaseKind::MySql,
                triggers: (mode == Mode::Export && !legacy_source)
                    || source_kind != DatabaseKind::MySql,
                routines: source_kind == DatabaseKind::PostgreSql
                    || (mode == Mode::Export
                        && source_kind == DatabaseKind::MySql
                        && !legacy_source),
                events: mode == Mode::Export
                    && source_kind == DatabaseKind::MySql
                    && !legacy_source,
                ..Default::default()
            },
            batch,
            table_filter,
            data_table,
            restore_database,
            restore_new: false,
            restore_triggers: false,
            restore_definer: true,
            restore_review: None,
            dialog_scroll: ScrollHandle::new(),
            sample_scroll: ScrollHandle::new(),
            sample_table: None,
            sample_failed: false,
            custom_sync: false,
            upsert_check: None,
            upsert_result: None,
            upsert_control: Arc::default(),
            upsert_details: false,
            preview_file: None,
            schema: true,
            data: mode != Mode::Copy,
            reviewed: None,
            confirm_after_preview: false,
            confirm_window: None,
            running: false,
            previewing: false,
            progress: Progress::default(),
            result: None,
            control: Arc::default(),
            task: None,
            subscriptions,
        };
        if mode == Mode::ImportConnection {
            view.apply_sync(
                false,
                view.supports_upsert(),
                transfer::SchemaMode::CreateMissing,
            );
        }
        view
    }

    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        self.catalog_control.cancel();
        self.catalog_sequence += 1;
        let sequence = self.catalog_sequence;
        self.catalog_task = None;
        self.catalog.clear();
        self.catalog_error = false;
        self.catalog_notice.clear();
        self.permissions = transfer::ReadPermissions::default();
        self.options.excluded_objects.clear();
        if self.mode == Mode::ImportFile {
            return;
        }
        let saved = self.choices[self.source].clone();
        let source = self.source;
        let snapshot = saved.clone();
        let database = self.source_db.read(cx).value().trim().to_string();
        if database.is_empty() {
            return;
        }
        self.catalog_control = Arc::default();
        let control = self.catalog_control.clone();
        self.write_log(crate::operation_log::Phase::Preview, None, cx);
        self.catalog_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let requested = database.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    saved.endpoint(requested).and_then(|endpoint| {
                        let (preview, notice) = transfer::catalog(&endpoint, &control)?;
                        let permissions = transfer::read_permissions(&endpoint, &preview, &control);
                        Ok((preview, notice, permissions))
                    })
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.catalog_sequence != sequence {
                    return;
                }
                this.catalog_task = None;
                if this.source != source
                    || this.source_db.read(cx).value().trim() != database
                    || this
                        .owner
                        .upgrade()
                        .is_none_or(|owner| !owner.read(cx).connection_snapshot_current(&snapshot))
                {
                    cx.notify();
                    return;
                }
                match result {
                    Ok((preview, notice, permissions)) => {
                        this.permissions = permissions;
                        // Metadata failures are advisory: keep Execute available and let the
                        // user opt out of unreadable categories; never silently omit objects.
                        this.catalog_notice = notice;
                        this.catalog = preview.objects;
                        this.write_log(crate::operation_log::Phase::Succeeded, None, cx);
                    }
                    Err(error) => {
                        this.catalog_error = true;
                        this.write_log(crate::operation_log::Phase::Failed, Some(&error), cx);
                        this.export_error(&error, "catalog", cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn uses_page_backup(&self, cx: &App) -> bool {
        self.choices[self.source].profile.kind == DatabaseKind::Sqlite
            && self.schema
            && self.data
            && self.options.tables.is_none()
            && self.options.views
            && self.options.triggers
            && self.options.excluded_objects.is_empty()
            && (self.mode != Mode::Export
                || !std::path::Path::new(self.file.read(cx).value().as_str())
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("sql")))
    }
    fn write_log(
        &mut self,
        phase: crate::operation_log::Phase,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        use crate::operation_log::{Kind, Phase, Record};
        if matches!(phase, Phase::Started | Phase::Preview) {
            self.log_started = std::time::Instant::now();
        }
        let kind = match self.mode {
            Mode::Export => Kind::Export,
            Mode::Copy => Kind::Copy,
            _ => Kind::Import,
        };
        let mut record = Record::new(self.log_id, kind, phase);
        if self.mode != Mode::ImportFile {
            record.source = Some(self.choices[self.source].profile.id);
        }
        if self.mode != Mode::Export {
            record.target = Some(self.choices[self.target].profile.id);
        }
        record.elapsed_ms = self.log_started.elapsed().as_millis() as u64;
        record.rows = self.progress.rows;
        record.context = self.choices[self.source].profile.name.clone();
        record.bytes = self.progress.bytes;
        if let Some(error) = error {
            record.failure = crate::operation_log::failure_class(error);
        }
        if let Some(owner) = self.owner.upgrade()
            && let Some(log) = owner.read(cx).output.clone()
        {
            log.update(cx, |log, cx| log.operation(record, cx));
        }
    }
    fn destination(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.preview = Preview::default();
        self.sample_table = None;
        self.custom_sync = false;
        self.options.native_plan = None;
        self.options.allow_risky_schema = false;
        self.options.schema_mode = transfer::SchemaMode::CreateMissing;
        if mode == Mode::ImportConnection
            && self.choices[self.target].profile.kind != DatabaseKind::Sqlite
        {
            self.load_target_databases(cx);
        }
        self.reviewed = None;
        self.result = None;
        self.schema = mode != Mode::ImportConnection;
        self.source_charset.clear();
        if self.choices[self.source].profile.kind == DatabaseKind::MySql {
            self.options.views =
                mode == Mode::Export && !mysql::uses_legacy(&self.choices[self.source].profile);
            self.options.triggers =
                mode == Mode::Export && !mysql::uses_legacy(&self.choices[self.source].profile);
            self.options.routines =
                mode == Mode::Export && !mysql::uses_legacy(&self.choices[self.source].profile);
            self.options.events =
                mode == Mode::Export && !mysql::uses_legacy(&self.choices[self.source].profile);
        }
        self.data = true;
        self.options.write_mode = if self.supports_upsert() {
            WriteMode::Upsert
        } else {
            WriteMode::Append
        };
        let value = if mode == Mode::Copy {
            if self.choices[self.source].profile.kind == DatabaseKind::Sqlite {
                String::new()
            } else {
                format!("{}_copy", self.source_db.read(cx).value())
            }
        } else {
            self.choices[self.target].database_label()
        };
        self.target_db
            .update(cx, |input, cx| input.set_value(value, window, cx));
        cx.notify();
    }
    fn clickhouse_data_file(&self, cx: &App) -> bool {
        self.choices[self.source].profile.kind == DatabaseKind::ClickHouse
            && std::path::Path::new(self.file.read(cx).value().as_str())
                .extension()
                .is_some_and(|e| !e.eq_ignore_ascii_case("sql") && !e.eq_ignore_ascii_case("zip"))
    }
    fn signature(&self, cx: &App) -> String {
        serde_json::to_string(&(
            self.mode as u8,
            self.source,
            self.target,
            self.source_db.read(cx).value().as_str(),
            self.target_db.read(cx).value().as_str(),
            self.collation.read(cx).value().as_str(),
            self.file.read(cx).value().as_str(),
            self.schema,
            self.data,
            &self.options,
            self.batch.read(cx).value().as_str(),
            self.data_table.read(cx).value().as_str(),
            self.restore_new,
            self.restore_triggers,
            self.restore_definer,
            self.restore_database.read(cx).value().as_str(),
        ))
        .unwrap_or_default()
    }
    fn browse_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = dirs::document_dir().unwrap_or_else(|| PathBuf::from("."));
        let pick = cx.prompt_for_new_path(&directory, Some("database_copy.db"));
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(path))) = pick.await {
                let _ = cx.update(|window, cx| {
                    view.update(cx, |this, cx| {
                        this.target_db.update(cx, |input, cx| {
                            input.set_value(path.display().to_string(), window, cx)
                        })
                    })
                });
            }
        })
        .detach();
    }
    fn load_source_databases(&mut self, cx: &mut Context<Self>) {
        self.source_databases.clear();
        self.source_catalog_sequence += 1;
        let sequence = self.source_catalog_sequence;
        if self.choices[self.source].profile.kind == DatabaseKind::Sqlite {
            return;
        }
        let index = self.source;
        let saved = self.choices[index].clone();
        let snapshot = saved.clone();
        self.source_catalog_task = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let database = saved.database_label();
                    saved
                        .endpoint(database)
                        .and_then(|endpoint| transfer::database_names(&endpoint))
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.source_catalog_sequence != sequence
                    || this.source != index
                    || this
                        .owner
                        .upgrade()
                        .is_none_or(|owner| !owner.read(cx).connection_snapshot_current(&snapshot))
                {
                    return;
                }
                this.source_catalog_task = None;
                match result {
                    Ok(names) => this.source_databases = names,
                    Err(error) => feedback::error(error, cx),
                }
                cx.notify();
            });
        }));
    }
    fn load_target_databases(&mut self, cx: &mut Context<Self>) {
        self.target_databases.clear();
        let index = self.target;
        let saved = self.choices[index].clone();
        let snapshot = saved.clone();
        let database = saved.database_label();
        self.target_catalog_task = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    saved
                        .endpoint(database)
                        .and_then(|endpoint| transfer::database_names(&endpoint))
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.target != index
                    || this
                        .owner
                        .upgrade()
                        .is_none_or(|owner| !owner.read(cx).connection_snapshot_current(&snapshot))
                {
                    return;
                }
                this.target_catalog_task = None;
                match result {
                    Ok(names) => this.target_databases = names,
                    Err(error) => feedback::error(error, cx),
                }
                cx.notify();
            });
        }));
    }
    fn connection_picker(&self, source: bool, cx: &Context<Self>) -> AnyElement {
        let selected = if source { self.source } else { self.target };
        let values = self
            .choices
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.profile.clone()))
            .collect::<Vec<_>>();
        let view = cx.entity();
        Button::new(if source {
            "transfer-source"
        } else {
            "transfer-target"
        })
        .child(crate::connection_choice::identity(
            &self.choices[selected].profile,
        ))
        .disabled(self.running || self.previewing || (source && self.mode == Mode::Copy))
        .dropdown_menu(move |mut menu, _, _| {
            for (index, profile) in &values {
                let index = *index;
                let view = view.clone();
                menu = menu.item(crate::connection_choice::item(profile).on_click(
                    move |_, window, cx| {
                        view.update(cx, |this, cx| {
                            if source {
                                this.source = index;
                                this.load_source_databases(cx);
                                this.preview = Preview::default();
                                this.options.tables = None;
                                this.sample_table = None;
                                let value = this.choices[index].database_label();
                                this.source_db
                                    .update(cx, |input, cx| input.set_value(value, window, cx));
                            } else {
                                this.target = index;
                                this.target_databases.clear();
                                if this.mode == Mode::ImportConnection
                                    && this.choices[index].profile.kind != DatabaseKind::Sqlite
                                {
                                    this.load_target_databases(cx);
                                }
                                if this.mode != Mode::Copy {
                                    let value = this.choices[index].database_label();
                                    this.target_db
                                        .update(cx, |input, cx| input.set_value(value, window, cx));
                                }
                            }
                            if this.mode == Mode::ImportConnection {
                                this.custom_sync = false;
                                this.apply_sync(
                                    false,
                                    this.supports_upsert(),
                                    transfer::SchemaMode::CreateMissing,
                                );
                            }
                            this.reviewed = None;
                            this.result = None;
                            cx.notify();
                        })
                    },
                ));
            }
            menu.scrollable(true).min_w(px(360.)).max_h(px(320.))
        })
        .into_any_element()
    }
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let export = self.mode == Mode::Export;
        let sqlite = self.choices[self.source].profile.kind == DatabaseKind::Sqlite;
        let pick = if export {
            let ext = if self.choices[self.source].profile.kind == DatabaseKind::ClickHouse
                && self.schema
                && self.data
            {
                "zip"
            } else if sqlite
                && self.schema
                && self.data
                && self.options.tables.is_none()
                && self.options.views
                && self.options.triggers
            {
                "db"
            } else {
                "sql"
            };
            let raw = self.source_db.read(cx).value();
            let raw = if sqlite {
                std::path::Path::new(raw.as_str())
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                raw.to_string()
            };
            let stem = raw
                .chars()
                .map(|c| {
                    if c.is_control() || "<>:\"/\\|?*".contains(c) {
                        '_'
                    } else {
                        c
                    }
                })
                .collect::<String>();
            let stem = if stem.trim_matches([' ', '.']).is_empty() {
                "database"
            } else {
                stem.trim_matches([' ', '.'])
            };
            let name = format!(
                "{stem}_{}.{}",
                chrono::Local::now().format("%Y%m%d_%H%M%S_%3f"),
                ext
            );
            let directory = dirs::document_dir().unwrap_or_else(|| PathBuf::from("."));
            let task = cx.prompt_for_new_path(&directory, Some(&name));
            cx.background_executor()
                .spawn(async move { task.await.ok().and_then(Result::ok).flatten() })
        } else {
            let task = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(crate::locale::t(cx, "transfer.file")),
            });
            cx.background_executor().spawn(async move {
                task.await
                    .ok()
                    .and_then(Result::ok)
                    .flatten()
                    .and_then(|paths| paths.into_iter().next())
            })
        };
        cx.spawn_in(window, async move |view, cx| {
            if let Some(path) = pick.await {
                let _ = cx.update(|window, cx| {
                    view.update(cx, |this, cx| {
                        this.file.update(cx, |input, cx| {
                            input.set_value(path.display().to_string(), window, cx)
                        })
                    })
                });
            }
        })
        .detach();
    }
    fn supports_upsert(&self) -> bool {
        let source = &self.choices[self.source].profile;
        let target = &self.choices[self.target].profile;
        self.mode == Mode::ImportConnection
            && source.kind == target.kind
            && matches!(source.kind, DatabaseKind::MySql | DatabaseKind::Sqlite)
            && !mysql::uses_legacy(source)
            && !mysql::uses_legacy(target)
    }

    fn supports_sync_schema(&self) -> bool {
        let source = &self.choices[self.source].profile;
        let target = &self.choices[self.target].profile;
        self.supports_upsert()
            && source.kind == DatabaseKind::MySql
            && source.export_client_directory.is_empty()
            && target.export_client_directory.is_empty()
    }

    fn apply_sync(&mut self, schema: bool, upsert: bool, schema_mode: transfer::SchemaMode) {
        self.schema = schema;
        self.data = !schema || upsert;
        self.options.schema_mode = schema_mode;
        self.options.write_mode = if upsert {
            WriteMode::Upsert
        } else {
            WriteMode::Append
        };
        self.options.allow_risky_schema = false;
        self.options.native_plan = None;
        self.reviewed = None;
    }

    fn check_scope(&self, cx: &App) -> Option<UpsertCheck> {
        if !self.supports_upsert()
            || !self.data
            || self.options.write_mode != WriteMode::Upsert
            || self.catalog_task.is_some()
            || self.catalog_error
        {
            return None;
        }
        let source_db = self.source_db.read(cx).value().trim().to_owned();
        let target_db = self.target_db.read(cx).value().trim().to_owned();
        let tables: Vec<_> = self
            .catalog
            .iter()
            .filter(|item| {
                item.kind == "table"
                    && self
                        .options
                        .tables
                        .as_ref()
                        .is_none_or(|tables| tables.contains(&item.name))
            })
            .map(|item| item.name.clone())
            .collect();
        if source_db.is_empty() || target_db.is_empty() || tables.is_empty() {
            return None;
        }
        Some(UpsertCheck {
            source: self.source,
            target: self.target,
            source_db,
            target_db,
            tables,
            schema: self.schema.then_some(self.options.schema_mode),
        })
    }

    fn upsert_blocked(&self, cx: &App) -> bool {
        if !self.supports_upsert() || !self.data || self.options.write_mode != WriteMode::Upsert {
            return false;
        }
        self.upsert_check.is_none()
            || self.upsert_check != self.check_scope(cx)
            || !matches!(&self.upsert_result, Some(Ok(issues)) if issues.is_empty())
    }

    fn check_upsert(&mut self, cx: &mut Context<Self>) {
        let scope = self.check_scope(cx);
        if self.upsert_check == scope {
            return;
        }
        self.upsert_control.cancel();
        self.upsert_control = Arc::default();
        self.upsert_result = None;
        self.upsert_details = false;
        self.upsert_check = scope;
        let Some(scope) = &self.upsert_check else {
            return;
        };
        let source = self.choices[scope.source].clone();
        let target = self.choices[scope.target].clone();
        let source_db = scope.source_db.clone();
        let target_db = scope.target_db.clone();
        let tables = scope.tables.clone();
        let schema_mode = scope.schema;
        let control = self.upsert_control.clone();
        self.write_log(crate::operation_log::Phase::Preview, None, cx);
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let active = view
                .update(cx, |this, _| Arc::ptr_eq(&this.upsert_control, &control))
                .unwrap_or(false);
            if !active {
                return;
            }
            let work_control = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let source = source.endpoint(source_db)?;
                    let target = target.endpoint(target_db)?;
                    transfer::check_upsert_tables(
                        &source,
                        &target,
                        &tables,
                        schema_mode,
                        &work_control,
                    )
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                if !Arc::ptr_eq(&this.upsert_control, &control)
                    || this.upsert_check != this.check_scope(cx)
                {
                    return;
                }
                match result {
                    Ok(issues) => {
                        this.write_log(crate::operation_log::Phase::Succeeded, None, cx);
                        this.upsert_result = Some(Ok(issues));
                    }
                    Err(error) => {
                        this.write_log(crate::operation_log::Phase::Failed, Some(&error), cx);
                        this.upsert_result = Some(Err(()));
                        this.export_error(&error, "structure-preflight", cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_sync(&self, locked: bool, cx: &Context<Self>) -> Div {
        let active = if self.custom_sync {
            "transfer.sync.custom"
        } else if self.schema && self.data {
            "transfer.sync.structure_data"
        } else if self.schema {
            "transfer.sync.create"
        } else if self.options.write_mode == WriteMode::Upsert {
            "transfer.sync.update"
        } else {
            "transfer.sync.append"
        };
        let upsert = self.supports_upsert();
        let structure = self.supports_sync_schema();
        let owner = cx.entity().downgrade();
        let mut row = div().h_flex().flex_wrap().gap_2().child(
            Button::new("transfer-sync-method")
                .label(crate::locale::t(cx, active))
                .when(active == "transfer.sync.append", |button| {
                    button.tooltip(crate::locale::t(cx, "transfer.sync.append_tip"))
                })
                .dropdown_caret(true)
                .disabled(locked)
                .dropdown_menu(move |mut menu, _, cx| {
                    for (key, enabled) in [
                        ("transfer.sync.update", upsert),
                        ("transfer.sync.structure_data", structure),
                        ("transfer.sync.create", structure),
                        ("transfer.sync.append", true),
                        ("transfer.sync.custom", upsert),
                    ] {
                        if !enabled {
                            continue;
                        }
                        let owner = owner.clone();
                        menu = menu.item(PopupMenuItem::new(crate::locale::t(cx, key)).on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.custom_sync = key == "transfer.sync.custom";
                                    match key {
                                        "transfer.sync.update" => this.apply_sync(
                                            false,
                                            true,
                                            transfer::SchemaMode::CreateMissing,
                                        ),
                                        "transfer.sync.structure_data" => this.apply_sync(
                                            true,
                                            true,
                                            transfer::SchemaMode::Synchronize,
                                        ),
                                        "transfer.sync.create" => this.apply_sync(
                                            true,
                                            false,
                                            transfer::SchemaMode::CreateMissing,
                                        ),
                                        "transfer.sync.append" => this.apply_sync(
                                            false,
                                            false,
                                            transfer::SchemaMode::CreateMissing,
                                        ),
                                        _ => {}
                                    }
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    menu
                }),
        );
        let mut details = div().v_flex().gap_1().text_sm();
        if self.upsert_check.is_some() {
            match &self.upsert_result {
                None => {
                    row = row
                        .child(gpui_component::spinner::Spinner::new().small())
                        .child(crate::locale::t(cx, "transfer.sync.checking"))
                }
                Some(Err(())) => {
                    row = row
                        .child(gpui_component::Icon::new(IconName::TriangleAlert))
                        .child(crate::locale::t(cx, "transfer.sync.check_failed"))
                        .child(
                            Button::new("retry-upsert-check")
                                .ghost()
                                .icon(crate::assets::refresh_icon())
                                .label(crate::locale::t(cx, "transfer.catalog_retry"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.upsert_check = None;
                                    cx.notify();
                                })),
                        );
                }
                Some(Ok(issues)) if !issues.is_empty() => {
                    let count = issues.len().to_string();
                    row = row.child(
                        Button::new("transfer-upsert-issues")
                            .ghost()
                            .icon(IconName::TriangleAlert)
                            .label(crate::locale::tr(
                                cx,
                                "transfer.sync.issue_count",
                                &[("count", &count)],
                            ))
                            .tooltip(crate::locale::t(cx, "transfer.sync.issue_tip"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.upsert_details = !this.upsert_details;
                                if this.upsert_details {
                                    this.folded_objects.remove("table");
                                }
                                cx.notify();
                            })),
                    );
                    if self.upsert_details {
                        for (table, issue) in issues {
                            let key = match issue {
                                transfer::UpsertIssue::SourcePrimary => {
                                    "transfer.sync.source_primary"
                                }
                                transfer::UpsertIssue::TargetMissing => {
                                    "transfer.sync.target_missing"
                                }
                                transfer::UpsertIssue::Mismatch => "transfer.sync.mismatch",
                                transfer::UpsertIssue::SecondaryUnique
                                    if self.options.schema_mode
                                        == transfer::SchemaMode::Synchronize
                                        && self.schema =>
                                {
                                    "transfer.sync.source_unique"
                                }
                                transfer::UpsertIssue::SecondaryUnique => {
                                    "transfer.sync.target_unique"
                                }
                            };
                            details =
                                details.child(crate::locale::tr(cx, key, &[("table", table)]));
                        }
                        details = details.child(crate::locale::t(cx, "transfer.sync.issue_tip"));
                    }
                }
                _ => {}
            }
        }
        div()
            .v_flex()
            .gap_2()
            .child(crate::locale::t(cx, "transfer.sync.method"))
            .child(row)
            .child(details)
    }

    fn preview_sample(&mut self, cx: &mut Context<Self>) {
        if self.running || self.previewing {
            return;
        }
        let source = self.choices[self.source].clone();
        let database = self.source_db.read(cx).value().trim().to_string();
        let sample = self.sample_table.clone();
        self.preview = Preview::default();
        self.sample_failed = false;
        self.sample_scroll.set_offset(point(px(0.), px(0.)));
        self.write_log(crate::operation_log::Phase::Preview, None, cx);
        let signature = self.signature(cx);
        self.previewing = true;
        let work = cx.background_executor().spawn(async move {
            let endpoint = source.endpoint(database)?;
            transfer::preview_grid(&endpoint, sample.as_deref())
        });
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |this, cx| {
                this.previewing = false;
                if this.signature(cx) != signature {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(preview) => {
                        this.write_log(crate::operation_log::Phase::Succeeded, None, cx);
                        if this.sample_table.is_some() {
                            this.preview = preview;
                        }
                    }
                    Err(error) => {
                        this.sample_failed = true;
                        this.write_log(crate::operation_log::Phase::Failed, Some(&error), cx);
                        this.export_error(&error, "source-preview", cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn preview(&mut self, cx: &mut Context<Self>) {
        if self.running || self.previewing || self.catalog_task.is_some() {
            return;
        }
        let source = self.choices[self.source].clone();
        let database = self.source_db.read(cx).value().trim().to_string();
        let file = PathBuf::from(self.file.read(cx).value().as_str());
        let mode = self.mode;
        let target = self.choices[self.target].clone();
        let target_database = self.target_db.read(cx).value().trim().to_owned();
        self.write_log(crate::operation_log::Phase::Preview, None, cx);
        let signature = self.signature(cx);
        self.previewing = true;
        let sample = self
            .sample_table
            .clone()
            .filter(|name| {
                self.options
                    .tables
                    .as_ref()
                    .is_none_or(|tables| tables.contains(name))
            })
            .or_else(|| {
                self.options
                    .tables
                    .as_ref()
                    .and_then(|tables| tables.first().cloned())
            });
        self.result = None;
        self.reviewed = None;
        self.control = Arc::default();
        let control = self.control.clone();
        let mut options = self.options.clone();
        if self.restore_new {
            options.restore = Some(turbodbn_services::database::mysql_restore::Options {
                database: self.restore_database.read(cx).value().trim().to_string(),
                data: self.data,
                triggers: self.restore_triggers,
                current_definer: self.restore_definer,
            });
        }

        if self.mode == Mode::ImportFile && self.clickhouse_data_file(cx) {
            options.tables = Some(vec![self.data_table.read(cx).value().trim().to_string()]);
        }
        options.batch_size = if self.uses_page_backup(cx) {
            1000
        } else {
            self.batch.read(cx).value().parse().unwrap_or(0)
        };
        let contents = Contents {
            schema: self.schema,
            data: self.data,
        };
        let restore_preview_label = crate::locale::t(cx, "restore.preview").to_string();
        let data_headers = vec![
            crate::locale::t(cx, "clickhouse.transfer.file_format").to_string(),
            crate::locale::t(cx, "transfer.unit.bytes").to_string(),
        ];
        let work = cx.background_executor().spawn(async move {
            let source_endpoint = if mode == Mode::ImportFile {
                Endpoint {
                    profile: source.profile.clone(),
                    password: String::new(),
                }
            } else {
                source.endpoint(database.clone())?
            };
            let target_endpoint = if mode == Mode::Export {
                None
            } else {
                Some(target.endpoint(
                    if mode == Mode::Copy && target.profile.kind == DatabaseKind::MySql {
                        String::new()
                    } else if mode == Mode::Copy {
                        target.profile.database.clone()
                    } else {
                        target_database.clone()
                    },
                )?)
            };
            let charset = transfer::preflight(
                &source_endpoint,
                target_endpoint.as_ref(),
                mode,
                &target_database,
                &control,
            )?;
            transfer::validate_options(
                &source_endpoint,
                target_endpoint.as_ref(),
                mode,
                contents,
                &options,
                &control,
            )?;
            let result = if mode == Mode::ImportFile {
                use std::io::Read;
                let snapshot = Arc::new(transfer::freeze_file(&file, &control)?);
                let mut bytes = vec![];
                std::fs::File::open(snapshot.path())
                    .map_err(|_| "无法读取导入文件")?
                    .take(32768)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "无法读取导入文件")?;
                if let Some(restore) = &options.restore {
                    let text =
                        std::fs::read_to_string(snapshot.path()).map_err(|_| "restore.limit")?;
                    let adapted =
                        turbodbn_services::database::mysql_restore::adapt(&text, restore)?;
                    Ok((
                        Preview {
                            table: format!(
                                "{} → {} · {}",
                                adapted.source_databases.join(", "),
                                restore.database,
                                restore_preview_label
                            ),
                            columns: vec!["#".into(), "SQL".into()],
                            rows: std::iter::once(vec![
                                adapted.tables.to_string(),
                                adapted.duplicates.to_string(),
                                adapted.removed_drops.to_string(),
                                adapted.skipped_data.to_string(),
                                adapted.skipped_triggers.to_string(),
                                adapted.changed_definers.to_string(),
                            ])
                            .chain(
                                adapted
                                    .sql
                                    .lines()
                                    .take(200)
                                    .enumerate()
                                    .map(|(i, l)| vec![(i + 1).to_string(), l.to_string()]),
                            )
                            .collect(),
                            ..Default::default()
                        },
                        Some(snapshot),
                    ))
                } else if source.profile.kind == DatabaseKind::ClickHouse
                    && file
                        .extension()
                        .is_some_and(|e| !e.eq_ignore_ascii_case("sql"))
                {
                    Ok((
                        Preview {
                            table: file
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            columns: data_headers,
                            rows: vec![vec![
                                file.extension()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                snapshot
                                    .as_file()
                                    .metadata()
                                    .map_err(|_| "clickhouse.http.response")?
                                    .len()
                                    .to_string(),
                            ]],
                            ..Default::default()
                        },
                        Some(snapshot),
                    ))
                } else if bytes.starts_with(b"SQLite format 3\0") {
                    if source.profile.kind != DatabaseKind::Sqlite {
                        return Err("SQLite 文件只能恢复到 SQLite 连接".into());
                    }
                    let mut endpoint = source.endpoint(database)?;
                    endpoint.profile.sqlite_path = snapshot.path().display().to_string();
                    transfer::preview_grid(&endpoint, sample.as_deref())
                        .map(|grid| (grid, Some(snapshot)))
                } else {
                    Ok((
                        Preview {
                            table: file
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            columns: vec!["#".into(), "SQL".into()],
                            rows: String::from_utf8_lossy(&bytes)
                                .lines()
                                .take(200)
                                .enumerate()
                                .map(|(i, line)| vec![(i + 1).to_string(), line.to_owned()])
                                .collect(),
                            ..Default::default()
                        },
                        Some(snapshot),
                    ))
                }
            } else {
                Ok((Preview::default(), None))
            };
            let native_plan = if contents.schema
                && matches!(mode, Mode::Copy | Mode::ImportConnection)
                && source_endpoint.profile.kind == DatabaseKind::MySql
                && !mysql::uses_legacy(&source_endpoint.profile)
                && source_endpoint.profile.export_client_directory.is_empty()
            {
                Some(transfer::mysql_transfer_plan(
                    &source_endpoint,
                    target_endpoint.as_ref().ok_or("transfer.native.target")?,
                    mode,
                    &target_database,
                    &options,
                    &control,
                )?)
            } else {
                None
            };
            result.map(|(mut preview, file)| {
                preview.native_plan = native_plan;
                (preview, file, charset)
            })
        });
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |this, cx| {
                this.previewing = false;
                match result {
                    Ok((mut preview, file, charset)) if this.signature(cx) == signature => {
                        if this.restore_new
                            && let Some(row) = preview.rows.first_mut()
                            && row.len() == 6
                        {
                            let summary = crate::locale::tr(
                                cx,
                                "restore.summary",
                                &[
                                    ("tables", &row[0]),
                                    ("duplicates", &row[1]),
                                    ("drops", &row[2]),
                                    ("data", &row[3]),
                                    ("triggers", &row[4]),
                                    ("definers", &row[5]),
                                ],
                            )
                            .to_string();
                            *row = vec![String::new(), summary];
                        }

                        if this.restore_new
                            && let Some((_, callback)) = &this.restore_review
                        {
                            callback(
                                turbodbn_core::notebook::RestoreOptions {
                                    database: this
                                        .restore_database
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string(),
                                    data: this.data,
                                    triggers: this.restore_triggers,
                                    current_definer: this.restore_definer,
                                },
                                cx,
                            );
                        }
                        this.source_charset = charset;
                        this.write_log(crate::operation_log::Phase::Succeeded, None, cx);
                        this.options.native_plan = preview.native_plan.take();
                        if this.mode == Mode::ImportFile {
                            this.preview = preview;
                        }
                        this.preview_file = file;
                        this.reviewed = Some(this.signature(cx));
                        if this.confirm_after_preview {
                            this.confirm_after_preview = false;
                            let owner = cx.entity().downgrade();
                            let handle = this.confirm_window.take();
                            cx.defer(move |cx| {
                                if let Some(handle) = handle {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        let _ =
                                            owner.update(cx, |this, cx| this.confirm(window, cx));
                                    });
                                }
                            });
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        this.confirm_after_preview = false;
                        this.write_log(crate::operation_log::Phase::Failed, Some(&error), cx);
                        this.export_error(&error, "preflight", cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn save_restore(&mut self, cx: &mut Context<Self>) {
        if self.reviewed.as_ref() != Some(&self.signature(cx)) {
            feedback::error(crate::locale::t(cx, "restore.preview_required"), cx);
            return;
        }
        let Some(snapshot) = self.preview_file.clone() else {
            return;
        };
        let options = turbodbn_services::database::mysql_restore::Options {
            database: self.restore_database.read(cx).value().trim().to_string(),
            data: self.data,
            triggers: self.restore_triggers,
            current_definer: self.restore_definer,
        };
        let directory = dirs::document_dir().unwrap_or_else(|| PathBuf::from("."));
        let name = format!(
            "restore_{}_{}.sql",
            options.database,
            chrono::Local::now().format("%Y%m%d_%H%M%S")
        );
        let pick = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = pick.await {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        use std::io::Write;
                        let source = std::fs::read_to_string(snapshot.path())
                            .map_err(|_| "restore.limit")?;
                        let preview =
                            turbodbn_services::database::mysql_restore::adapt(&source, &options)?;
                        let mut staged = tempfile::NamedTempFile::new_in(
                            path.parent().ok_or("compare.save_failed")?,
                        )
                        .map_err(|_| "compare.save_failed")?;
                        staged
                            .write_all(preview.sql.as_bytes())
                            .map_err(|_| "compare.save_failed")?;
                        staged
                            .persist_noclobber(path)
                            .map_err(|_| "compare.save_failed")?;
                        Ok::<_, String>(())
                    })
                    .await;
                let _ = cx.update(|cx| match result {
                    Ok(()) => feedback::success(crate::locale::t(cx, "feedback.saved"), cx),
                    Err(error) => feedback::error(crate::locale::message(cx, &error), cx),
                });
            }
        })
        .detach();
    }
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running || self.previewing || self.upsert_blocked(cx) {
            return;
        }
        let native_structure = self.schema
            && matches!(self.mode, Mode::Copy | Mode::ImportConnection)
            && self.choices[self.source].profile.kind == DatabaseKind::MySql
            && !mysql::uses_legacy(&self.choices[self.source].profile)
            && self.choices[self.source]
                .profile
                .export_client_directory
                .is_empty();
        if native_structure
            && (self.reviewed.as_ref() != Some(&self.signature(cx))
                || self.options.native_plan.as_ref().is_none_or(|p| p.blocked))
        {
            if self.reviewed.as_ref() != Some(&self.signature(cx)) {
                self.confirm_after_preview = true;
                self.confirm_window = Some(window.window_handle());
                self.preview(cx);
            } else {
                feedback::error(crate::locale::t(cx, "transfer.sync.review_risks"), cx);
            }
            return;
        }
        if self.restore_new && self.reviewed.as_ref() != Some(&self.signature(cx)) {
            feedback::error(crate::locale::t(cx, "restore.preview_required"), cx);
            return;
        }
        if self.schema && self.permissions.blocks(&self.options) {
            feedback::error(crate::locale::t(cx, "transfer.permission_selected"), cx);
            return;
        }
        if matches!(self.mode, Mode::Export | Mode::ImportFile)
            && self.file.read(cx).value().trim().is_empty()
        {
            feedback::error(crate::locale::t(cx, "transfer.choose_file"), cx);
            return;
        }
        if self.mode == Mode::Copy && self.target_db.read(cx).value().trim().is_empty() {
            feedback::error(crate::locale::t(cx, "transfer.new_required"), cx);
            return;
        }
        if !self.schema && !self.data {
            feedback::error(crate::locale::t(cx, "transfer.choose_contents"), cx);
            return;
        }
        let batch_value = if self.uses_page_backup(cx) {
            Ok(1000)
        } else {
            self.batch.read(cx).value().parse::<usize>()
        };
        let Ok(batch) = batch_value else {
            feedback::error(crate::locale::t(cx, "transfer.invalid_batch"), cx);
            return;
        };
        if !(1..=10000).contains(&batch) {
            feedback::error(crate::locale::t(cx, "transfer.invalid_batch"), cx);
            return;
        }
        let signature = self.signature(cx);
        let view = cx.entity().downgrade();
        let target = if self.mode == Mode::Export {
            self.file.read(cx).value().to_string()
        } else {
            format!(
                "{} / {}",
                self.choices[self.target].profile.name,
                self.target_db.read(cx).value()
            )
        };
        let target = if self.mode == Mode::Export {
            target
        } else {
            format!(
                "{target} · {}",
                self.choices[self.target].profile.environment
            )
        };
        let source = if self.mode == Mode::ImportFile {
            self.file.read(cx).value().to_string()
        } else {
            format!(
                "{} / {}",
                self.choices[self.source].profile.name,
                self.source_db.read(cx).value()
            )
        };
        let mut body = format!(
            "{}: {source}\n{}: {target}\n{}",
            crate::locale::t(
                cx,
                if self.mode == Mode::ImportFile {
                    "transfer.input_file"
                } else {
                    "transfer.source"
                }
            ),
            crate::locale::t(
                cx,
                if self.mode == Mode::Export {
                    "transfer.output_file"
                } else {
                    "transfer.target"
                }
            ),
            crate::locale::t(
                cx,
                match self.mode {
                    Mode::Export => "transfer.confirm_export",
                    Mode::Copy => "transfer.confirm_copy",
                    Mode::ImportConnection => "transfer.confirm_connection",
                    Mode::ImportFile => "transfer.confirm_body",
                }
            )
        );
        if self.mode == Mode::ImportFile && self.clickhouse_data_file(cx) {
            body.push_str(&crate::locale::tr(
                cx,
                "clickhouse.transfer.confirm_table",
                &[("table", self.data_table.read(cx).value().trim())],
            ));
        }
        if self.mode != Mode::ImportFile {
            let tables = self
                .options
                .tables
                .as_ref()
                .map(|tables| tables.join(", "))
                .unwrap_or_else(|| crate::locale::t(cx, "transfer.all_tables").to_string());
            body.push('\n');
            body.push_str(&crate::locale::tr(
                cx,
                "transfer.confirm_tables",
                &[("tables", &tables)],
            ));
        }
        if let Some(plan) = &self.options.native_plan {
            let sql = plan
                .steps
                .iter()
                .map(|s| s.sql.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            body.push_str("\n\n");
            body.push_str(&crate::locale::t(cx, "transfer.native.confirm"));
            body.push('\n');
            body.push_str(&sql);
        }
        if self.restore_new {
            body.push_str(&crate::locale::tr(
                cx,
                "restore.confirm",
                &[("database", self.restore_database.read(cx).value().trim())],
            ));
        }
        if self.mode == Mode::ImportConnection {
            body.push('\n');
            body.push_str(&crate::locale::t(
                cx,
                match self.options.write_mode {
                    WriteMode::Append => "transfer.mode.append",
                    WriteMode::Replace => "transfer.mode.replace_warning",
                    WriteMode::Upsert => "transfer.mode.upsert",
                },
            ));
        }
        feedback::confirm_preview(
            crate::locale::t(cx, "transfer.execute"),
            body,
            window,
            cx,
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    if !this.running && this.signature(cx) == signature {
                        this.start(cx);
                    }
                });
            },
        );
    }
    fn start(&mut self, cx: &mut Context<Self>) {
        let valid = self.owner.upgrade().is_some_and(|owner| {
            let owner = owner.read(cx);
            let indices = match self.mode {
                Mode::Export => vec![self.source],
                Mode::ImportFile => vec![self.target],
                _ => vec![self.source, self.target],
            };
            indices.into_iter().all(|index| {
                let choice = &self.choices[index];
                owner
                    .generation
                    .get(&choice.profile.id)
                    .copied()
                    .unwrap_or_default()
                    == choice.generation
                    && owner.profiles.iter().any(|p| p == &choice.baseline)
            })
        });
        if !valid {
            feedback::error(crate::locale::t(cx, "transfer.connection_changed"), cx);
            return;
        }

        let source = self.choices[self.source].clone();
        let target = self.choices[self.target].clone();
        let source_db = self.source_db.read(cx).value().trim().to_string();
        let target_db = self.target_db.read(cx).value().trim().to_string();
        let frozen = if self.reviewed.as_ref() == Some(&self.signature(cx)) {
            self.preview_file.clone()
        } else {
            None
        };
        let file = if self.mode == Mode::ImportFile {
            frozen
                .as_ref()
                .map(|file| file.path().to_path_buf())
                .unwrap_or_else(|| PathBuf::from(self.file.read(cx).value().as_str()))
        } else {
            PathBuf::from(self.file.read(cx).value().as_str())
        };
        let mode = self.mode;
        let mut options = self.options.clone();
        if self.restore_new {
            options.restore = Some(turbodbn_services::database::mysql_restore::Options {
                database: self.restore_database.read(cx).value().trim().to_string(),
                data: self.data,
                triggers: self.restore_triggers,
                current_definer: self.restore_definer,
            });
        }

        if self.mode == Mode::ImportFile && self.clickhouse_data_file(cx) {
            options.tables = Some(vec![self.data_table.read(cx).value().trim().to_string()]);
        }
        options.batch_size = self.batch.read(cx).value().parse().unwrap_or(1000);
        options.collation = (self.mode == Mode::Copy
            && self.choices[self.target].profile.kind == DatabaseKind::MySql)
            .then(|| self.collation.read(cx).value().trim().to_string())
            .filter(|s| !s.is_empty());
        let contents = Contents {
            schema: self.schema,
            data: self.data,
        };
        self.control = Arc::default();
        let control = self.control.clone();
        let (tx, rx) = async_channel::bounded(16);
        self.running = true;
        self.write_log(crate::operation_log::Phase::Started, None, cx);
        self.progress = Progress {
            importing: self.mode == Mode::ImportFile,
            ..Default::default()
        };
        self.result = None;
        std::thread::spawn(move || {
            let _keep_file = frozen;
            let result = (|| {
                let source = if mode == Mode::ImportFile {
                    Endpoint {
                        profile: source.profile.clone(),
                        password: String::new(),
                    }
                } else {
                    source.endpoint(source_db)?
                };
                let target = if mode == Mode::Export {
                    None
                } else {
                    Some(target.endpoint(if mode == Mode::Copy {
                        if target.profile.kind == DatabaseKind::MySql {
                            String::new()
                        } else {
                            target.profile.database.clone()
                        }
                    } else {
                        target_db.clone()
                    })?)
                };
                Job {
                    mode,
                    source,
                    target,
                    database: target_db,
                    file,
                    contents,
                    options,
                }
                .run(control.clone(), &tx)
            })();
            let result = if result.is_err() && control.is_cancelled() {
                Err("任务已取消；已提交的目标内容可能保留，请核对结果".into())
            } else {
                result
            };
            let _ = tx.send_blocking(TransferEvent::Done(result));
        });
        self.task = Some(cx.spawn(async move |view, cx| {
            while let Ok(event) = rx.recv().await {
                let done = matches!(&event, TransferEvent::Done(_));
                if view
                    .update(cx, |this, cx| {
                        match event {
                            TransferEvent::Progress(progress) => {
                                this.progress = progress;
                                if this.log_progress.elapsed() >= std::time::Duration::from_secs(1)
                                {
                                    this.write_log(crate::operation_log::Phase::Progress, None, cx);
                                    this.log_progress = std::time::Instant::now();
                                }
                            }
                            TransferEvent::Done(result) => {
                                this.write_log(
                                    if this.control.is_cancelled() {
                                        crate::operation_log::Phase::Cancelled
                                    } else if result.is_ok() {
                                        crate::operation_log::Phase::Succeeded
                                    } else {
                                        crate::operation_log::Phase::Failed
                                    },
                                    result.as_ref().err().map(String::as_str),
                                    cx,
                                );
                                this.running = false;
                                this.preview_file = None;
                                if let Err(error) = &result {
                                    this.export_error(error, "transfer", cx);
                                } else {
                                    feedback::success(crate::locale::t(cx, "transfer.done"), cx);
                                }
                                if result.is_ok() && this.mode == Mode::Copy {
                                    let profile = this.choices[this.target].profile.clone();
                                    let name = this.target_db.read(cx).value().trim().to_string();
                                    let _ = this.owner.update(cx, |owner, cx| {
                                        if matches!(
                                            profile.kind,
                                            DatabaseKind::MySql | DatabaseKind::PostgreSql
                                        ) && owner.profiles.iter().any(|p| {
                                            p.id == profile.id
                                                && connection_secret::same_target(p, &profile)
                                        }) && let Some(info) = owner.info.get_mut(&profile.id)
                                            && !info.databases.contains(&name)
                                        {
                                            info.databases.push(name);
                                        }
                                        cx.notify();
                                    });
                                }
                                this.result = Some(result);
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        }));
        cx.notify();
    }
}
impl TransferView {
    fn render_progress(&self, cx: &Context<Self>) -> Div {
        let source = if self.mode == Mode::ImportFile {
            self.file.read(cx).value().to_string()
        } else {
            format!(
                "{} / {}",
                self.choices[self.source].profile.name,
                self.source_db.read(cx).value()
            )
        };
        let done = self.result.as_ref().is_some_and(Result::is_ok);
        let percent = if done {
            100.
        } else {
            self.progress
                .total
                .filter(|n| *n > 0)
                .map(|total| 100. * self.progress.completed as f32 / total as f32)
                .unwrap_or(0.)
                .min(99.)
        };
        div()
            .v_flex()
            .gap_3()
            .when(done && self.mode == Mode::Export, |el| {
                el.child(
                    Button::new("export-open-folder")
                        .icon(IconName::FolderOpen)
                        .label(crate::locale::t(cx, "transfer.open_folder"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            crate::feedback::reveal_parent(
                                PathBuf::from(this.file.read(cx).value().as_str()),
                                cx,
                            )
                        })),
                )
            })
            .child(format!(
                "{} → {}",
                source,
                if self.mode == Mode::Export {
                    self.file.read(cx).value().to_string()
                } else {
                    format!(
                        "{} / {}",
                        self.choices[self.target].profile.name,
                        self.target_db.read(cx).value()
                    )
                }
            ))
            .when(self.running, |el| {
                el.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(gpui_component::spinner::Spinner::new().small())
                        .child(crate::locale::t(
                            cx,
                            if self.control.is_cancelled() {
                                "transfer.cancelling"
                            } else if self.progress.importing {
                                "transfer.importing"
                            } else {
                                "transfer.exporting"
                            },
                        )),
                )
            })
            .child(gpui_component::progress::Progress::new().value(percent))
            .child(crate::locale::tr(
                cx,
                "transfer.progress",
                &[
                    ("bytes", &self.progress.bytes.to_string()),
                    (
                        "rows",
                        &if matches!(self.progress.unit, transfer::Unit::Tables)
                            && self.choices[self.source].profile.kind != DatabaseKind::ClickHouse
                        {
                            self.progress.rows.to_string()
                        } else {
                            "—".into()
                        },
                    ),
                    ("done", &self.progress.completed.to_string()),
                    (
                        "total",
                        &self
                            .progress
                            .total
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "—".into()),
                    ),
                    (
                        "unit",
                        crate::locale::t(
                            cx,
                            match self.progress.unit {
                                transfer::Unit::Bytes => "transfer.unit.bytes",
                                transfer::Unit::Tables => "transfer.unit.tables",
                                transfer::Unit::Pages => "transfer.unit.pages",
                                transfer::Unit::Unknown => "transfer.unit.unknown",
                            },
                        )
                        .as_ref(),
                    ),
                ],
            ))
            .when_some(self.result.as_ref(), |el, result| {
                el.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(if result.is_ok() {
                            IconName::CircleCheck
                        } else {
                            IconName::Info
                        })
                        .child(match result {
                            Ok(()) => crate::locale::t(
                                cx,
                                if self.mode == Mode::Export {
                                    "transfer.export_done"
                                } else if self.choices[self.source].profile.kind
                                    == DatabaseKind::ClickHouse
                                {
                                    "clickhouse.transfer.submitted"
                                } else {
                                    "transfer.done"
                                },
                            )
                            .to_string(),
                            Err(_) => crate::locale::t(cx, "transfer.failed").to_string(),
                        }),
                )
            })
            .when(self.result.as_ref().is_some_and(Result::is_err), |row| {
                row.child(
                    Button::new("transfer-error-details")
                        .icon(IconName::Info)
                        .label(crate::locale::t(cx, "export.error.details"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let error = this
                                .result
                                .as_ref()
                                .and_then(|r| r.as_ref().err())
                                .map(|e| e.as_str())
                                .unwrap_or("transfer.failed");
                            let text = this.diagnostic_text(error, "transfer", cx);
                            window.open_dialog(cx, move |dialog, _, cx| {
                                let text = text.clone();
                                dialog
                                    .title(crate::locale::t(cx, "export.error.details"))
                                    .child(text.clone())
                                    .footer(move |_, _, _, cx| {
                                        let text = text.clone();
                                        vec![
                                            feedback::actions()
                                                .child(feedback::close_button(cx))
                                                .child(
                                                    Button::new("copy-transfer-detail")
                                                        .label(crate::locale::t(
                                                            cx,
                                                            "feedback.copy",
                                                        ))
                                                        .on_click(move |_, _, cx| {
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    text.clone(),
                                                                ),
                                                            )
                                                        }),
                                                )
                                                .into_any_element(),
                                        ]
                                    })
                            });
                        })),
                )
            })
    }
}
impl TransferView {
    fn file_field(&self, locked: bool, cx: &Context<Self>) -> Div {
        div()
            .h_flex()
            .gap_2()
            .on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, window, cx| {
                    if locked || this.mode != Mode::ImportFile {
                        return;
                    }
                    let [path] = paths.paths() else {
                        feedback::error(crate::locale::t(cx, "transfer.drop.single_sql"), cx);
                        return;
                    };
                    if !path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("sql"))
                    {
                        feedback::error(crate::locale::t(cx, "transfer.drop.single_sql"), cx);
                        return;
                    }
                    this.file.update(cx, |input, cx| {
                        input.set_value(path.display().to_string(), window, cx)
                    });
                    cx.notify();
                }),
            )
            .child(
                Input::new(&self.file)
                    .cleanable(true)
                    .disabled(locked)
                    .flex_1(),
            )
            .child(
                Button::new("transfer-browse")
                    .icon(IconName::FolderOpen)
                    .disabled(locked)
                    .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
            )
            .when(
                self.mode == Mode::Export
                    && self.choices[self.source].profile.kind == DatabaseKind::ClickHouse,
                |el| {
                    let owner = cx.entity().downgrade();
                    let extension = std::path::Path::new(self.file.read(cx).value().as_str())
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("sql")
                        .to_ascii_uppercase();
                    el.child(
                        Button::new("clickhouse-export-format")
                            .label(extension)
                            .disabled(locked)
                            .dropdown_menu(move |mut menu, _, _| {
                                for ext in
                                    ["sql", "zip", "csv", "tsv", "jsonl", "parquet", "native"]
                                {
                                    let owner = owner.clone();
                                    menu = menu.item(
                                        gpui_component::menu::PopupMenuItem::new(
                                            ext.to_ascii_uppercase(),
                                        )
                                        .on_click(
                                            move |_, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    let mut path = PathBuf::from(
                                                        this.file.read(cx).value().as_str(),
                                                    );
                                                    if path.as_os_str().is_empty() {
                                                        path = dirs::document_dir()
                                                            .unwrap_or_else(|| PathBuf::from("."))
                                                            .join("clickhouse-export.sql");
                                                    }
                                                    path.set_extension(ext);
                                                    this.file.update(cx, |input, cx| {
                                                        input.set_value(
                                                            path.display().to_string(),
                                                            window,
                                                            cx,
                                                        )
                                                    });
                                                    if !matches!(ext, "sql" | "zip") {
                                                        this.schema = false;
                                                        this.data = true;
                                                    }
                                                    this.reviewed = None;
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    );
                                }
                                menu
                            }),
                    )
                },
            )
    }
    fn scroll_form(&self, body: Div, height: Pixels) -> Div {
        div()
            .relative()
            .min_w_0()
            .max_h(height)
            .child(
                div()
                    .id("transfer-window-scroll")
                    .max_h(height)
                    .pr_4()
                    .track_scroll(&self.dialog_scroll)
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(14.))
                    .child(
                        gpui_component::scroll::Scrollbar::vertical(&self.dialog_scroll)
                            .scrollbar_show(gpui_component::scroll::ScrollbarShow::Always),
                    ),
            )
    }

    fn render_preview(&self, cx: &Context<Self>) -> Div {
        let sql = self.mode == Mode::ImportFile
            && self.preview.objects.is_empty()
            && (self.choices[self.source].profile.kind != DatabaseKind::ClickHouse
                || std::path::Path::new(self.file.read(cx).value().as_str())
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("sql")));
        let width = if sql { px(680.) } else { px(150.) };
        let mut grid = div().v_flex().min_w_0().gap_1();
        let mut rows = div()
            .v_flex()
            .min_w_full()
            .w(width * self.preview.columns.len() as f32
                - if sql { width - px(44.) } else { px(0.) });
        let mut header = div()
            .h_flex()
            .bg(cx.theme().secondary)
            .border_b_1()
            .border_color(cx.theme().border);
        for (index, name) in self.preview.columns.iter().enumerate() {
            header = header.child(
                div()
                    .w(if sql && index == 0 { px(44.) } else { width })
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(name.clone()),
            );
        }
        rows = rows.child(header);
        for row in &self.preview.rows {
            let mut line = div().h_flex().border_b_1().border_color(cx.theme().border);
            for (index, value) in row.iter().enumerate() {
                line = line.child(
                    div()
                        .w(if sql && index == 0 { px(44.) } else { width })
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(value.clone()),
                );
            }
            rows = rows.child(line);
        }
        grid = grid.child(
            div()
                .relative()
                .min_w_0()
                .border_1()
                .border_color(cx.theme().border)
                .text_sm()
                .child(
                    div()
                        .id("transfer-preview-grid")
                        .max_h(px(if sql { 250. } else { 190. }))
                        .track_scroll(&self.sample_scroll)
                        .overflow_scroll()
                        .child(rows),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .child(
                            gpui_component::scroll::Scrollbar::new(&self.sample_scroll)
                                .scrollbar_show(gpui_component::scroll::ScrollbarShow::Always),
                        ),
                ),
        );
        grid
    }
}
impl Render for TransferView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = (window.viewport_size().height - px(125.)).clamp(px(100.), px(560.));
        let _keep = &self.subscriptions;
        if self.running || self.result.is_some() {
            return self.scroll_form(self.render_progress(cx), height);
        }
        self.check_upsert(cx);
        let sample_open = self.sample_table.is_some();
        let locked = self.running || self.previewing;
        let kind = self.choices[self.source].profile.kind;
        let sqlite = kind == DatabaseKind::Sqlite;
        let legacy = mysql::uses_legacy(&self.choices[self.source].profile);
        let file_import = self.mode == Mode::ImportFile;
        let mut left = div().v_flex().gap_2().flex_1().min_w_0();
        if file_import {
            left = left.child(self.file_field(locked, cx));
        } else {
            left = left.child(self.connection_picker(true, cx));
            if self.mode == Mode::Export && kind == DatabaseKind::MySql && !legacy {
                left = left.child(crate::locale::t(
                    cx,
                    if !self.choices[self.source]
                        .profile
                        .export_client_directory
                        .is_empty()
                    {
                        "export.client.external_mode"
                    } else {
                        "export.client.internal_mode"
                    },
                ));
            }

            if self.mode == Mode::Copy || sqlite {
                left = left.child(crate::locale::tr(
                    cx,
                    "transfer.source_database",
                    &[("database", self.source_db.read(cx).value().as_str())],
                ));
                if self.mode == Mode::Copy {
                    let charset = if self.source_charset.is_empty() {
                        crate::locale::t(cx, "transfer.charset_pending").to_string()
                    } else {
                        self.source_charset.clone()
                    };
                    left = left.child(crate::locale::tr(
                        cx,
                        "transfer.source_charset",
                        &[("charset", &charset)],
                    ));
                }
            } else {
                let mut names = self.source_databases.clone();
                if let Some(owner) = self.owner.upgrade()
                    && let Some(info) = owner
                        .read(cx)
                        .info
                        .get(&self.choices[self.source].profile.id)
                {
                    for name in &info.databases {
                        if !names.contains(name) {
                            names.push(name.clone());
                        }
                    }
                }
                let selected = self.source_db.read(cx).value().to_string();
                let search = if names.contains(&selected) {
                    String::new()
                } else {
                    selected.to_lowercase()
                };
                let owner = cx.entity().downgrade();
                left =
                    left.child(crate::locale::t(cx, "transfer.source_database_picker"))
                        .child(
                            div()
                                .h_flex()
                                .gap_2()
                                .child(
                                    Input::new(&self.source_db)
                                        .cleanable(true)
                                        .disabled(locked)
                                        .flex_1(),
                                )
                                .child(
                                    Button::new("source-database-list")
                                        .ghost()
                                        .icon(IconName::ChevronDown)
                                        .disabled(locked)
                                        .dropdown_menu(move |mut menu, _, _| {
                                            for name in names.iter().filter(|name| {
                                                search.is_empty()
                                                    || name.to_lowercase().contains(&search)
                                            }) {
                                                let owner = owner.clone();
                                                let name = name.clone();
                                                menu = menu.item(
                                                    PopupMenuItem::new(name.clone()).on_click(
                                                        move |_, window, cx| {
                                                            let _ = owner.update(cx, |this, cx| {
                                                                this.source_db.update(
                                                                    cx,
                                                                    |input, cx| {
                                                                        input.set_value(
                                                                            name.clone(),
                                                                            window,
                                                                            cx,
                                                                        )
                                                                    },
                                                                )
                                                            });
                                                        },
                                                    ),
                                                );
                                            }
                                            menu.scrollable(true).min_w(px(360.)).max_h(px(320.))
                                        }),
                                )
                                .child(
                                    Button::new("refresh-source-databases")
                                        .ghost()
                                        .icon(crate::assets::refresh_icon())
                                        .disabled(locked || self.source_catalog_task.is_some())
                                        .tooltip(crate::locale::t(cx, "dbwork.refresh"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.load_source_databases(cx)
                                        })),
                                ),
                        );
            }
        }
        let mut right = div().v_flex().gap_2().flex_1().min_w_0();
        if self.mode == Mode::Export {
            right = right.child(self.file_field(locked, cx));
        } else {
            right = right.child(self.connection_picker(false, cx));
            if self.mode == Mode::Copy || !sqlite {
                right = right
                    .child(crate::locale::t(
                        cx,
                        if self.mode == Mode::Copy {
                            "transfer.new_database"
                        } else {
                            "transfer.database"
                        },
                    ))
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                Input::new(&self.target_db)
                                    .cleanable(true)
                                    .disabled(locked)
                                    .flex_1(),
                            )
                            .when(self.mode == Mode::ImportConnection && !sqlite, |el| {
                                let mut names = self
                                    .owner
                                    .upgrade()
                                    .and_then(|owner| {
                                        owner
                                            .read(cx)
                                            .info
                                            .get(&self.choices[self.target].profile.id)
                                            .map(|info| info.databases.clone())
                                    })
                                    .unwrap_or_default();
                                for name in &self.target_databases {
                                    if !names.contains(name) {
                                        names.push(name.clone());
                                    }
                                }
                                el.child(
                                    Button::new("target-database-list")
                                        .ghost()
                                        .icon(IconName::ChevronDown)
                                        .tooltip(crate::locale::t(cx, "transfer.database"))
                                        .disabled(locked)
                                        .dropdown_menu({
                                            let owner = cx.entity().downgrade();
                                            move |mut menu, _, _| {
                                                for name in &names {
                                                    let owner = owner.clone();
                                                    let name = name.clone();
                                                    menu = menu.item(
                                                        PopupMenuItem::new(name.clone()).on_click(
                                                            move |_, window, cx| {
                                                                let _ =
                                                                    owner.update(cx, |this, cx| {
                                                                        this.target_db.update(
                                                                            cx,
                                                                            |input, cx| {
                                                                                input.set_value(
                                                                                    name.clone(),
                                                                                    window,
                                                                                    cx,
                                                                                )
                                                                            },
                                                                        );
                                                                    });
                                                            },
                                                        ),
                                                    );
                                                }
                                                menu.scrollable(true)
                                                    .min_w(px(360.))
                                                    .max_h(px(320.))
                                            }
                                        }),
                                )
                            })
                            .when(sqlite && self.mode == Mode::Copy, |el| {
                                el.child(
                                    Button::new("new-sqlite-target")
                                        .icon(IconName::FolderOpen)
                                        .disabled(locked)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.browse_target(window, cx)
                                        })),
                                )
                            }),
                    );
            } else {
                right = right.child(self.choices[self.target].database_label());
            }
            if self.mode == Mode::Copy && kind == DatabaseKind::MySql && !legacy {
                right = right
                    .child(crate::locale::t(cx, "transfer.collation"))
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                Input::new(&self.collation)
                                    .cleanable(true)
                                    .disabled(locked)
                                    .flex_1(),
                            )
                            .child(
                                Button::new("collation-presets")
                                    .ghost()
                                    .icon(IconName::ChevronDown)
                                    .disabled(locked)
                                    .dropdown_menu({
                                        let owner = cx.entity().downgrade();
                                        move |mut menu, _, _| {
                                            for value in [
                                                "utf8mb4_general_ci",
                                                "utf8mb4_unicode_ci",
                                                "utf8mb4_bin",
                                                "utf8_general_ci",
                                                "utf8_unicode_ci",
                                                "utf8_bin",
                                            ] {
                                                let owner = owner.clone();
                                                menu =
                                                    menu.item(PopupMenuItem::new(value).on_click(
                                                        move |_, window, cx| {
                                                            let _ = owner.update(cx, |this, cx| {
                                                                this.collation.update(
                                                                    cx,
                                                                    |input, cx| {
                                                                        input.set_value(
                                                                            value, window, cx,
                                                                        )
                                                                    },
                                                                )
                                                            });
                                                        },
                                                    ));
                                            }
                                            menu
                                        }
                                    }),
                            ),
                    );
            }
            if self.mode == Mode::Copy && !sqlite {
                right = right.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::locale::t(cx, "dbwork.copy.charset")),
                );
            }
        }
        // Shared title and control rows keep both endpoints aligned even when their details differ.
        let source_label = crate::locale::t(
            cx,
            if file_import {
                "transfer.input_file"
            } else {
                "transfer.source"
            },
        );
        let target_label = crate::locale::t(
            cx,
            if self.mode == Mode::Export {
                "transfer.output_file"
            } else {
                "transfer.target"
            },
        );
        let endpoints = if sample_open || window.viewport_size().width < px(680.) {
            div()
                .v_flex()
                .gap_2()
                .child(source_label)
                .child(left)
                .child(target_label)
                .child(right)
        } else {
            div()
                .v_flex()
                .gap_2()
                .child(
                    div()
                        .h_flex()
                        .gap_4()
                        .child(div().flex_1().min_w_0().child(source_label))
                        .child(div().w_4().flex_shrink_0())
                        .child(div().flex_1().min_w_0().child(target_label)),
                )
                .child(
                    div()
                        .h_flex()
                        .items_start()
                        .gap_4()
                        .child(left)
                        .child(
                            div()
                                .w_4()
                                .h(px(28.))
                                .flex_shrink_0()
                                .h_flex()
                                .items_center()
                                .child(IconName::ArrowRight),
                        )
                        .child(right),
                )
        };
        let mut body = div().v_flex().gap_3();
        if self.export_flow {
            let mut destinations = div().h_flex().gap_2();
            for (index, mode, key) in [
                (0usize, Mode::Export, "transfer.destination.file"),
                (1, Mode::Copy, "transfer.destination.new"),
                (2, Mode::ImportConnection, "transfer.destination.existing"),
            ] {
                destinations = destinations.child(
                    Button::new(("transfer-destination", index))
                        .label(crate::locale::t(cx, key))
                        .selected(self.mode == mode)
                        .disabled(locked)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.destination(mode, window, cx)
                        })),
                );
            }
            body = body.child(destinations);
        }
        body = body.child(endpoints);
        if file_import && kind == DatabaseKind::MySql {
            body = body.child(
                gpui_component::checkbox::Checkbox::new("restore-new-database")
                    .label(crate::locale::t(cx, "restore.new"))
                    .checked(self.restore_new)
                    .disabled(locked)
                    .on_click(cx.listener(|this, value, _, cx| {
                        this.restore_new = *value;
                        this.schema = true;
                        this.data = false;
                        this.reviewed = None;
                        cx.notify();
                    })),
            );
            if self.restore_new {
                body = body
                    .child(
                        Input::new(&self.restore_database)
                            .cleanable(true)
                            .disabled(locked),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap_3()
                            .child(
                                gpui_component::checkbox::Checkbox::new("restore-data")
                                    .label(crate::locale::t(cx, "transfer.data"))
                                    .checked(self.data)
                                    .disabled(locked)
                                    .on_click(cx.listener(|this, v, _, cx| {
                                        this.data = *v;
                                        this.reviewed = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                gpui_component::checkbox::Checkbox::new("restore-triggers")
                                    .label(crate::locale::t(cx, "restore.triggers"))
                                    .checked(self.restore_triggers)
                                    .disabled(locked)
                                    .on_click(cx.listener(|this, v, _, cx| {
                                        this.restore_triggers = *v;
                                        this.reviewed = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                gpui_component::checkbox::Checkbox::new("restore-definer")
                                    .label(crate::locale::t(cx, "restore.current_definer"))
                                    .checked(self.restore_definer)
                                    .disabled(locked)
                                    .on_click(cx.listener(|this, v, _, cx| {
                                        this.restore_definer = *v;
                                        this.reviewed = None;
                                        cx.notify();
                                    })),
                            ),
                    );
            }
        }

        if kind == DatabaseKind::ClickHouse {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::locale::t(cx, "clickhouse.transfer.help")),
            );
            if file_import && self.clickhouse_data_file(cx) {
                body = body.child(
                    Input::new(&self.data_table)
                        .cleanable(true)
                        .disabled(locked),
                );
            }
        }
        if self.mode == Mode::Export {
            body = body.child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(crate::locale::t(cx, "transfer.line_endings"))
                    .child(
                        Button::new("export-line-endings")
                            .label(if self.options.crlf { "CRLF" } else { "LF" })
                            .disabled(locked)
                            .tooltip(crate::locale::t(cx, "transfer.line_endings"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.options.crlf = !this.options.crlf;
                                this.reviewed = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if !file_import {
            let existing = self.mode == Mode::ImportConnection;
            let show_custom = !existing || self.custom_sync;
            if existing {
                body = body.child(self.render_sync(locked, cx));
            }
            let params = div()
                .h_flex()
                .flex_wrap()
                .gap_3()
                .child(
                    gpui_component::checkbox::Checkbox::new("transfer-schema")
                        .label(crate::locale::t(cx, "transfer.schema"))
                        .checked(self.schema)
                        .disabled(locked || self.mode == Mode::Copy)
                        .on_click(cx.listener(|this, value, _, cx| {
                            this.schema = *value;
                            if *value && !this.supports_sync_schema() {
                                this.options.write_mode = WriteMode::Append;
                            }
                            this.reviewed = None;
                            cx.notify();
                        })),
                )
                .child(
                    gpui_component::checkbox::Checkbox::new("transfer-data")
                        .label(crate::locale::t(cx, "transfer.data"))
                        .checked(self.data)
                        .disabled(locked)
                        .on_click(cx.listener(|this, value, _, cx| {
                            this.data = *value;
                            if !*value {
                                this.options.write_mode = WriteMode::Append;
                            }
                            this.reviewed = None;
                            cx.notify();
                        })),
                );
            if show_custom {
                body = body.child(params);
            }
            if self.schema
                && matches!(self.mode, Mode::Copy | Mode::ImportConnection)
                && kind == DatabaseKind::MySql
                && !legacy
                && self.choices[self.source]
                    .profile
                    .export_client_directory
                    .is_empty()
            {
                if show_custom {
                    body = body.child(crate::locale::t(cx, "transfer.schema.title"));
                    let label = match self.options.schema_mode {
                        transfer::SchemaMode::CreateMissing => "transfer.schema.create",
                        transfer::SchemaMode::Synchronize => "transfer.schema.sync",
                        transfer::SchemaMode::Rebuild => "transfer.schema.rebuild",
                    };
                    let owner = cx.entity().downgrade();
                    body = body.child(
                        Button::new("transfer-schema-mode")
                            .label(crate::locale::t(cx, label))
                            .dropdown_caret(true)
                            .disabled(locked || self.mode == Mode::Copy)
                            .dropdown_menu(move |mut menu, _, cx| {
                                for (mode, key) in [
                                    (
                                        transfer::SchemaMode::CreateMissing,
                                        "transfer.schema.create",
                                    ),
                                    (transfer::SchemaMode::Synchronize, "transfer.schema.sync"),
                                    (transfer::SchemaMode::Rebuild, "transfer.schema.rebuild"),
                                ] {
                                    let owner = owner.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(crate::locale::t(cx, key)).on_click(
                                            move |_, _, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.options.schema_mode = mode;
                                                    this.options.write_mode = if this.data
                                                        && mode != transfer::SchemaMode::Rebuild
                                                    {
                                                        WriteMode::Upsert
                                                    } else {
                                                        WriteMode::Append
                                                    };
                                                    this.options.allow_risky_schema = false;
                                                    this.options.native_plan = None;
                                                    this.reviewed = None;
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    );
                                }
                                menu
                            }),
                    );
                    let hint = match self.options.schema_mode {
                        transfer::SchemaMode::CreateMissing => "transfer.schema.create_hint",
                        transfer::SchemaMode::Synchronize => "transfer.schema.sync_hint",
                        transfer::SchemaMode::Rebuild => "transfer.schema.rebuild_hint",
                    };
                    body = body.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(crate::locale::t(cx, hint)),
                    );
                }
                if self.options.schema_mode == transfer::SchemaMode::Synchronize
                    && (!existing
                        || self
                            .options
                            .native_plan
                            .as_ref()
                            .is_some_and(|plan| plan.blocked)
                        || self.options.allow_risky_schema)
                {
                    body = body.child(
                        gpui_component::checkbox::Checkbox::new("allow-risky-schema")
                            .label(crate::locale::t(cx, "transfer.schema.risky"))
                            .checked(self.options.allow_risky_schema)
                            .disabled(locked)
                            .on_click(cx.listener(|this, value, _, cx| {
                                this.options.allow_risky_schema = *value;
                                this.options.native_plan = None;
                                this.reviewed = None;
                                cx.notify();
                            })),
                    );
                }
                if self.reviewed.as_ref() == Some(&self.signature(cx))
                    && let Some(plan) = &self.options.native_plan
                {
                    let sql = plan
                        .steps
                        .iter()
                        .map(|s| s.sql.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let copy = sql.clone();
                    body = body.child(
                        Button::new("copy-schema-sync-sql")
                            .icon(IconName::Copy)
                            .label(crate::locale::t(cx, "transfer.schema.copy_sql"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                            }),
                    );
                    body = body.child(
                        div()
                            .id("schema-sync-preview")
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .child(sql),
                    );
                    if plan.blocked {
                        body = body.child(crate::locale::t(cx, "transfer.sync.review_risks"));
                    }
                }
            }
            if self.data {
                let mode_label = match self.options.write_mode {
                    WriteMode::Append => "transfer.mode.append",
                    WriteMode::Replace => "transfer.mode.replace",
                    WriteMode::Upsert => "transfer.mode.upsert",
                };
                let view = cx.entity();
                let supports_upsert = self.supports_upsert();
                body = body.child(
                    div()
                        .h_flex()
                        .gap_3()
                        .flex_wrap()
                        .when(existing && show_custom, |el| {
                            el.child(
                                Button::new("transfer-write-mode")
                                    .label(crate::locale::t(cx, mode_label))
                                    .dropdown_caret(true)
                                    .disabled(
                                        locked
                                            || (self.schema
                                                && (self.options.schema_mode
                                                    == transfer::SchemaMode::Rebuild
                                                    || !self.choices[self.source]
                                                        .profile
                                                        .export_client_directory
                                                        .is_empty())),
                                    )
                                    .dropdown_menu(move |mut menu, _, cx| {
                                        for (mode, label) in [
                                            (WriteMode::Append, "transfer.mode.append"),
                                            (WriteMode::Replace, "transfer.mode.replace"),
                                            (WriteMode::Upsert, "transfer.mode.upsert"),
                                        ] {
                                            let view = view.clone();
                                            menu = menu.item(
                                                PopupMenuItem::new(crate::locale::t(cx, label))
                                                    .disabled(
                                                        mode != WriteMode::Append
                                                            && !supports_upsert,
                                                    )
                                                    .on_click(move |_, _, cx| {
                                                        view.update(cx, |this, cx| {
                                                            this.options.write_mode = mode;
                                                            this.reviewed = None;
                                                            cx.notify();
                                                        });
                                                    }),
                                            );
                                        }
                                        menu
                                    }),
                            )
                        })
                        .child(crate::locale::t(cx, "transfer.batch"))
                        .child(
                            Input::new(&self.batch)
                                .cleanable(true)
                                .w(px(90.))
                                .disabled(locked || self.uses_page_backup(cx)),
                        ),
                );
            }
            if self.uses_page_backup(cx) {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::locale::t(cx, "transfer.page_backup")),
                );
            }
            body = body.child(Input::new(&self.table_filter).cleanable(true));
            let tables = self
                .catalog
                .iter()
                .filter(|o| o.kind == "table")
                .map(|o| o.name.clone())
                .collect::<Vec<_>>();
            let table_query = self.table_filter.read(cx).value().to_lowercase();
            if !tables.is_empty()
                && !legacy
                && tables
                    .iter()
                    .any(|name| name.to_lowercase().contains(&table_query))
            {
                let all = tables.clone();
                let query = self.table_filter.read(cx).value().to_lowercase();
                let folded = self.folded_objects.contains("table") && query.is_empty();
                let mut list = div().v_flex().pl_16();
                for (index, name) in tables
                    .iter()
                    .enumerate()
                    .filter(|(_, name)| name.to_lowercase().contains(&query))
                {
                    let selected = self
                        .options
                        .tables
                        .as_ref()
                        .is_none_or(|items| items.contains(name));
                    let name = name.clone();
                    let all = all.clone();
                    let sample = name.clone();
                    list = list.child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().overflow_hidden()
                            .child(
                                gpui_component::checkbox::Checkbox::new(("transfer-table", index))
                                    .label(name.clone())
                                    .checked(selected)
                                    .disabled(locked)
                                    .on_click(cx.listener(move |this, value: &bool, _, cx| {
                                        let items =
                                            this.options.tables.get_or_insert_with(|| all.clone());
                                        if *value {
                                            if !items.contains(&name) {
                                                items.push(name.clone());
                                            }
                                        } else {
                                            items.retain(|n| n != &name);
                                        }
                                        this.reviewed = None;
                                        cx.notify();
                                    })),
                            ))
                            .when(self.upsert_details && matches!(&self.upsert_result, Some(Ok(issues)) if issues.iter().any(|(table, _)| table == &sample)), |row| {
                                row.child(gpui_component::Icon::new(IconName::TriangleAlert).text_color(cx.theme().warning))
                            })
                            .child(
                                Button::new(("sample-table", index))
                                    .ghost()
                                    .icon(IconName::Search)
                                    .tooltip(crate::locale::t(cx, "transfer.sample.query"))
                                    .disabled(locked)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.sample_table = Some(sample.clone());
                                        this.preview_sample(cx);
                                    })),
                            ),
                    );
                }
                body = body
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                Button::new("fold-transfer-tables")
                                    .ghost()
                                    .icon(if folded {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this.folded_objects.remove("table") {
                                            this.folded_objects.insert("table".into());
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                gpui_component::checkbox::Checkbox::new("all-transfer-tables")
                                    .label(format!(
                                        "{} ({})",
                                        crate::locale::t(cx, "transfer.objects.tables"),
                                        tables.len()
                                    ))
                                    .checked(self.options.tables.is_none())
                                    .disabled(locked)
                                    .on_click(cx.listener(|this, value, _, cx| {
                                        this.options.tables =
                                            if *value { None } else { Some(Vec::new()) };
                                        this.reviewed = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when(!folded, |el| el.child(list));
            }
        }
        if !file_import {
            for (group, label) in [
                ("view", "transfer.objects.views"),
                ("trigger", "transfer.objects.triggers"),
                ("routine", "transfer.objects.routines"),
                ("event", "transfer.objects.events"),
            ] {
                let query = self.table_filter.read(cx).value().to_lowercase();
                let names = self
                    .catalog
                    .iter()
                    .filter(|o| {
                        o.kind == group
                            || (group == "routine"
                                && matches!(o.kind.as_str(), "function" | "procedure"))
                    })
                    .map(|o| (o.kind.clone(), o.name.clone()))
                    .collect::<Vec<_>>();
                let total = names.len();
                let names = names
                    .into_iter()
                    .filter(|(_, name)| name.to_lowercase().contains(&query))
                    .collect::<Vec<_>>();
                if names.is_empty() && !query.is_empty() {
                    continue;
                }
                let folded = self.folded_objects.contains(group) && query.is_empty();
                let group_denied = self.permissions.denied(group);
                let checked = match group {
                    "view" => self.options.views,
                    "trigger" => self.options.triggers,
                    "routine" => self.options.routines,
                    _ => self.options.events,
                };
                let supported = sqlite && matches!(group, "view" | "trigger")
                    || kind == DatabaseKind::MySql
                        && !legacy
                        && matches!(
                            self.mode,
                            Mode::Export | Mode::Copy | Mode::ImportConnection
                        );
                body = body.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            Button::new(SharedString::from(format!("object-fold-{group}")))
                                .ghost()
                                .icon(if folded {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.folded_objects.remove(group) {
                                        this.folded_objects.insert(group.into());
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            gpui_component::checkbox::Checkbox::new(SharedString::from(format!(
                                "object-group-{group}"
                            )))
                            .label(format!("{} ({})", crate::locale::t(cx, label), total))
                            .checked(checked && self.schema)
                            .disabled(
                                locked
                                    || !supported
                                    || group_denied
                                    || !self.schema
                                    || (group == "view" && self.options.tables.is_some()),
                            )
                            .on_click(cx.listener(
                                move |this, value, _, cx| {
                                    match group {
                                        "view" => this.options.views = *value,
                                        "trigger" => this.options.triggers = *value,
                                        "routine" => this.options.routines = *value,
                                        _ => this.options.events = *value,
                                    };
                                    this.reviewed = None;
                                    cx.notify();
                                },
                            )),
                        ),
                );
                if !folded {
                    let individual = sqlite || (kind == DatabaseKind::MySql && group == "view");
                    let checked = checked
                        && self.schema
                        && !(group == "view" && self.options.tables.is_some());
                    let exclusions = self.options.excluded_objects.clone();
                    let count = names.len();
                    body = body.child(
                        uniform_list(
                            SharedString::from(format!("object-list-{group}")),
                            count,
                            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|index| {
                                        let object = names[index].clone();
                                        let selected = checked && !exclusions.contains(&object);
                                        gpui_component::checkbox::Checkbox::new(SharedString::from(
                                            format!("export-object-{group}-{index}"),
                                        ))
                                        .label(object.1.clone())
                                        .tooltip(move |window, cx| {
                                            gpui_component::tooltip::Tooltip::new(crate::locale::t(
                                                cx,
                                                if group_denied {
                                                    "transfer.permission_denied"
                                                } else if !individual {
                                                    "transfer.type_selection_only"
                                                } else {
                                                    "transfer.permission_advisory"
                                                },
                                            ))
                                            .build(window, cx)
                                        })
                                        .checked(selected)
                                        .disabled(
                                            locked
                                                || !individual
                                                || !checked
                                                || !supported
                                                || group_denied,
                                        )
                                        .on_click(cx.listener(move |this, value: &bool, _, cx| {
                                            this.options.excluded_objects.retain(|o| o != &object);
                                            if !*value {
                                                this.options.excluded_objects.push(object.clone());
                                            }
                                            this.reviewed = None;
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                    })
                                    .collect()
                            }),
                        )
                        .h(px((count.min(4) * 28) as f32))
                        .ml_16(),
                    );
                }
            }
            if self
                .permissions
                .0
                .values()
                .any(|p| *p == transfer::ReadPermission::Denied)
            {
                let types = [
                    ("view", "transfer.objects.views"),
                    ("trigger", "transfer.objects.triggers"),
                    ("routine", "transfer.objects.routines"),
                    ("event", "transfer.objects.events"),
                ]
                .into_iter()
                .filter(|(kind, _)| self.permissions.denied(kind))
                .map(|(_, key)| crate::locale::t(cx, key).to_string())
                .collect::<Vec<_>>()
                .join(", ");
                body =
                    body.child(div().text_sm().text_color(cx.theme().warning).child(
                        crate::locale::tr(
                            cx,
                            "transfer.permission_denied_types",
                            &[("types", &types)],
                        ),
                    ))
                    .child(
                        Button::new("remove-denied-transfer-objects")
                            .icon(IconName::Close)
                            .label(crate::locale::t(cx, "transfer.permission_remove"))
                            .disabled(locked)
                            .on_click(cx.listener(|this, _, _, cx| {
                                for kind in ["view", "trigger", "routine", "event"] {
                                    if this.permissions.denied(kind) {
                                        match kind {
                                            "view" => this.options.views = false,
                                            "trigger" => this.options.triggers = false,
                                            "routine" => this.options.routines = false,
                                            _ => this.options.events = false,
                                        }
                                    }
                                }
                                this.reviewed = None;
                                cx.notify();
                            })),
                    );
            }
            if self
                .permissions
                .0
                .values()
                .any(|permission| *permission == transfer::ReadPermission::Unknown)
            {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::locale::t(cx, "transfer.permission_unknown")),
                );
            }
            if !self.permissions.0.is_empty() {
                body = body.child(
                    Button::new("recheck-transfer-permissions")
                        .ghost()
                        .icon(crate::assets::refresh_icon())
                        .label(crate::locale::t(cx, "transfer.permission_recheck"))
                        .disabled(locked || self.catalog_task.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.load_catalog(cx))),
                );
            }
            if !self.catalog_notice.is_empty() {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().warning)
                        .child(self.catalog_notice.clone()),
                );
            }
            if self.catalog_task.is_some() {
                body = body.child(crate::locale::t(cx, "transfer.catalog_loading"));
            }
            if self.catalog_error {
                body = body.child(
                    Button::new("reload-transfer-catalog")
                        .icon(crate::assets::refresh_icon())
                        .label(crate::locale::t(cx, "transfer.catalog_retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.load_catalog(cx))),
                );
            }
        }
        if self.mode == Mode::Export
            && self.schema
            && (!sqlite
                || std::path::Path::new(self.file.read(cx).value().as_str())
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("sql")))
        {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::locale::t(cx, "transfer.create_if_missing")),
            );
        }
        body = body
            .when(file_import, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::locale::t(
                            cx,
                            if self.restore_new {
                                "restore.hint"
                            } else {
                                "transfer.file_scope"
                            },
                        )),
                )
                .child(
                    Button::new("preview-input-file")
                        .icon(IconName::Search)
                        .label(crate::locale::t(cx, "transfer.preview"))
                        .disabled(locked)
                        .on_click(cx.listener(|this, _, _, cx| this.preview(cx))),
                )
            })
            .when(
                self.restore_new && self.reviewed.as_ref() == Some(&self.signature(cx)),
                |el| {
                    el.child(
                        Button::new("save-restore-sql")
                            .icon(IconName::FolderOpen)
                            .label(crate::locale::t(cx, "compare.save_sql"))
                            .disabled(locked)
                            .on_click(cx.listener(|this, _, _, cx| this.save_restore(cx))),
                    )
                },
            );
        if self.previewing && !sample_open {
            body = body.child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(gpui_component::spinner::Spinner::new().small())
                    .child(crate::locale::t(cx, "transfer.previewing")),
            );
        }
        if sample_open || (file_import && !self.preview.columns.is_empty()) {
            let title = self.sample_table.as_ref().unwrap_or(&self.preview.table);
            let mut pane = div().v_flex().flex_1().min_w_0().gap_2().child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(title.clone()),
                    )
                    .when(sample_open, |row| {
                        row.child(
                            Button::new("transfer-return")
                                .ghost()
                                .icon(IconName::ArrowLeft)
                                .label(crate::locale::t(cx, "transfer.sample.back"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sample_table = None;
                                    cx.notify();
                                })),
                        )
                    }),
            );
            pane = if self.previewing && sample_open {
                pane.child(gpui_component::spinner::Spinner::new().small())
                    .child(crate::locale::t(cx, "transfer.previewing"))
            } else if sample_open && self.sample_failed {
                pane.child(crate::locale::t(cx, "transfer.sample.failed"))
                    .child(
                        Button::new("transfer-retry-sample")
                            .ghost()
                            .icon(crate::assets::refresh_icon())
                            .label(crate::locale::t(cx, "transfer.catalog_retry"))
                            .on_click(cx.listener(|this, _, _, cx| this.preview_sample(cx))),
                    )
            } else if sample_open && self.preview.rows.is_empty() && self.preview.columns.is_empty()
            {
                pane.child(crate::locale::t(cx, "transfer.sample.empty"))
            } else {
                pane.child(self.render_preview(cx))
                    .when(sample_open && self.preview.rows.is_empty(), |pane| {
                        pane.child(crate::locale::t(cx, "transfer.sample.empty"))
                    })
            };
            div()
                .h_flex()
                .items_start()
                .gap_3()
                .min_w_0()
                .child(self.scroll_form(body, height).flex_1())
                .child(pane)
        } else {
            self.scroll_form(body, height)
        }
    }
}
