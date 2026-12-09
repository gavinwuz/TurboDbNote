use crate::locale::t;
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable, StyledExt, WindowExt,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    resizable::{resizable_panel, v_resizable},
    table::{Table, TableState},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use turbodbn_services::http_tool as engine;
#[path = "http_extras.rs"]
pub(crate) mod extras;
use crate::utilities::json_tree::JsonTree;
use extras::{ActualRequest, Environment, HistoryRequest};

type SavedPair = (String, String, bool, Option<std::path::PathBuf>);
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SavedRequest {
    #[serde(default)]
    descriptions: Vec<Vec<String>>,
    #[serde(default)]
    documentation: RequestDocumentation,
    #[serde(default)]
    kinds: Vec<Vec<String>>,
    #[serde(default)]
    drafts: Vec<Vec<SavedPair>>,
    #[serde(default)]
    upload: Option<(String, std::path::PathBuf)>,
    name: String,
    #[serde(default)]
    remark: String,
    #[serde(default)]
    group: String,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    mode: String,
    body: String,
    fields: Vec<(String, String)>,
    #[serde(default)]
    cookies: Vec<(String, String)>,
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct RequestDocumentation {
    request_schema: serde_json::Value,
    request_examples: serde_json::Value,
    responses: serde_json::Value,
    response_examples: serde_json::Value,
    path_parameters: serde_json::Value,
}
impl RequestDocumentation {
    fn has_content(&self) -> bool {
        !self.request_schema.is_null()
            || !self.responses.is_null()
            || !self.response_examples.is_null()
    }
}

struct Pair {
    description: Entity<InputState>,
    data_type: String,
    enabled: bool,
    key_was_empty: bool,
    file: Option<std::path::PathBuf>,
    key: Entity<InputState>,
    value: Entity<InputState>,
    _subs: Vec<Subscription>,
}
pub struct HttpTool {
    saved: Vec<SavedRequest>,
    history: Vec<HistoryRequest>,
    show_saved: bool,
    expanded_history: std::collections::HashSet<String>,
    expanded_saved: std::collections::HashSet<String>,
    history_scroll: ScrollHandle,
    output: Entity<crate::chat::AiLog>,
    task_id: uuid::Uuid,
    started: std::time::Instant,
    url: Entity<InputState>,
    remark: Entity<InputState>,
    remark_editing: bool,
    documentation: RequestDocumentation,
    documentation_tree: Entity<JsonTree>,
    group: String,
    environments: Vec<Environment>,
    saved_target: Option<(String, String)>,
    environment: usize,
    json_tree: Entity<JsonTree>,
    pending_save: Option<Task<()>>,
    saved_revision: u64,
    body: Entity<InputState>,
    file_field: Entity<InputState>,
    params: Vec<Pair>,
    headers: Vec<Pair>,
    form: Vec<Pair>,
    cookies: Vec<Pair>,
    sent_snapshot: Option<ActualRequest>,
    show_auto: bool,
    request_width: f32,
    request_height: f32,
    response: Entity<InputState>,
    response_headers: Entity<TableState<crate::query_grid::QueryGrid>>,
    method: String,
    mode: String,
    tab: usize,
    view: usize,
    file: Option<std::path::PathBuf>,
    result: Option<engine::Response>,
    error: SharedString,
    busy: bool,
    task: Option<Task<()>>,
    sequence: u64,
    cancel: Arc<AtomicBool>,
    syncing: bool,
    last_url: String,
    window: AnyWindowHandle,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}
impl HttpTool {
    pub fn new(
        output: Entity<crate::chat::AiLog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://"));
        let body = cx.new(|cx| InputState::new(window, cx).code_editor("json"));
        let file_field = cx.new(|cx| InputState::new(window, cx).default_value("file"));
        let response = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let sub = cx.subscribe_in(&url, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) && !this.syncing {
                this.sync_parameters(window, cx);
            }
        });
        let body_sub = cx.subscribe(&body, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            saved: vec![],
            history: vec![],
            show_saved: false,
            expanded_history: Default::default(),
            expanded_saved: Default::default(),
            history_scroll: ScrollHandle::new(),
            output,
            task_id: uuid::Uuid::new_v4(),
            started: std::time::Instant::now(),
            url,
            remark: cx
                .new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.http.remark"))),
            remark_editing: false,
            documentation: RequestDocumentation::default(),
            documentation_tree: cx.new(JsonTree::new),
            group: String::new(),
            saved_target: None,
            environments: vec![],
            environment: 0,
            json_tree: cx.new(JsonTree::new),
            pending_save: None,
            saved_revision: 0,
            body,
            file_field,
            params: vec![],
            headers: vec![],
            form: vec![],
            cookies: vec![],
            sent_snapshot: None,
            show_auto: false,
            request_width: 800.,
            request_height: 420.,
            response,
            response_headers: cx.new(|cx| {
                TableState::new(
                    crate::query_grid::QueryGrid::new(Default::default(), 0),
                    window,
                    cx,
                )
            }),
            method: "GET".into(),
            mode: "none".into(),
            tab: 0,
            view: 0,
            file: None,
            result: None,
            error: "".into(),
            busy: false,
            task: None,
            sequence: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            syncing: false,
            last_url: String::new(),
            window: window.window_handle(),
            scroll: ScrollHandle::new(),
            _subs: vec![sub, body_sub],
        }
    }
    fn save_request(&mut self, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().to_string();
        let mut documentation = self.documentation.clone();
        if let Some(response) = &self.result {
            let example = serde_json::json!({
                "code": response.status,
                "contentType": response.content_type,
                "data": response.body,
            });
            if !documentation.response_examples.is_array() {
                documentation.response_examples = serde_json::json!([]);
            }
            if let Some(examples) = documentation.response_examples.as_array_mut()
                && !examples.contains(&example)
                && examples.len() < 32
            {
                examples.push(example);
            }
        }
        let entry = SavedRequest {
            descriptions: [&self.params, &self.headers, &self.form, &self.cookies]
                .into_iter()
                .map(|rows| {
                    rows.iter()
                        .map(|pair| pair.description.read(cx).value().to_string())
                        .collect()
                })
                .collect(),
            documentation,
            kinds: [&self.params, &self.headers, &self.form, &self.cookies]
                .into_iter()
                .map(|rows| rows.iter().map(|p| p.data_type.clone()).collect())
                .collect(),
            drafts: [&self.params, &self.headers, &self.form, &self.cookies]
                .into_iter()
                .map(|rows| {
                    rows.iter()
                        .map(|p| {
                            (
                                p.key.read(cx).value().to_string(),
                                p.value.read(cx).value().to_string(),
                                p.enabled,
                                p.file.clone(),
                            )
                        })
                        .collect()
                })
                .collect(),
            upload: self
                .file
                .clone()
                .map(|f| (self.file_field.read(cx).value().to_string(), f)),
            remark: self.remark.read(cx).value().trim().to_owned(),
            group: self.group.clone(),
            name: format!("{} {}", self.method, url.split('?').next().unwrap_or(&url)),
            method: self.method.clone(),
            url,
            headers: values(&self.headers, cx),
            mode: self.mode.clone(),
            body: self.body.read(cx).value().to_string(),
            fields: values(&self.form, cx),
            cookies: values(&self.cookies, cx),
        };
        let previous = self.saved_target.as_ref();
        self.saved.retain(|s| {
            s.group != entry.group
                || (!(s.url == entry.url && s.method == entry.method)
                    && !previous.is_some_and(|(method, url)| *method == s.method && *url == s.url))
        });
        self.saved_target = Some((entry.method.clone(), entry.url.clone()));
        self.saved.insert(0, entry);
        self.saved.truncate(50);
        self.persist_saved(cx);
    }
    fn persist_saved(&mut self, cx: &mut Context<Self>) {
        self.saved_revision = self.saved_revision.wrapping_add(1);
        let saved = self.saved.clone();
        let pending = self.pending_save.take();
        self.pending_save = Some(cx.spawn(async move |_, cx| {
            if let Some(pending) = pending {
                pending.await;
            }
            let result =
                cx.background_executor()
                    .spawn(async move {
                        extras::save_encrypted("http-requests", extras::SAVED_ID, &saved)
                    })
                    .await;
            let _ = cx.update(|cx| {
                if result.is_ok() {
                    crate::feedback::success(t(cx, "tools.http.saved"), cx);
                } else if let Err(error) = result {
                    let message = crate::locale::message(cx, &error);
                    crate::feedback::action_error(
                        message.clone(),
                        t(cx, "export.error.details"),
                        move |window, cx| {
                            let detail = format!(
                                "{}\nStage: http-request-storage\nApp: {}",
                                message,
                                env!("CARGO_PKG_VERSION")
                            );
                            window.open_dialog(cx, move |dialog, _, cx| {
                                let copy = detail.clone();
                                dialog
                                    .title(t(cx, "export.error.details"))
                                    .child(detail.clone())
                                    .child(
                                        crate::feedback::actions()
                                            .child(crate::feedback::close_button(cx))
                                            .child(
                                                Button::new("copy-http-storage-detail")
                                                    .label(t(cx, "feedback.copy"))
                                                    .on_click(move |_, _, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(copy.clone()),
                                                        )
                                                    }),
                                            ),
                                    )
                            });
                        },
                        cx,
                    );
                }
            });
        }));
        cx.notify();
    }
    fn open_saved(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.saved.get(index).cloned() else {
            return;
        };
        self.group = saved.group.clone();
        self.saved_target = Some((saved.method.clone(), saved.url.clone()));
        self.remark_editing = false;
        self.documentation = saved.documentation.clone();
        let doc = serde_json::to_string_pretty(&self.documentation).unwrap_or_default();
        self.documentation_tree
            .update(cx, |tree, cx| tree.set_pretty(doc, cx));
        self.remark.update(cx, |input, cx| {
            input.set_value(saved.remark.clone(), window, cx)
        });
        self.cookies = saved
            .cookies
            .into_iter()
            .map(|(k, v)| self.pair(k, v, 3, window, cx))
            .collect();
        self.method = saved.method;
        self.mode = saved.mode;
        self.body
            .update(cx, |f, cx| f.set_value(saved.body, window, cx));
        self.url
            .update(cx, |f, cx| f.set_value(saved.url, window, cx));
        self.headers = saved
            .headers
            .into_iter()
            .map(|(k, v)| self.pair(k, v, 1, window, cx))
            .collect();
        self.form = saved
            .fields
            .into_iter()
            .map(|(k, v)| self.pair(k, v, 2, window, cx))
            .collect();
        if saved.drafts.len() == 4 {
            let mut rows = saved
                .drafts
                .into_iter()
                .enumerate()
                .map(|(kind, rows)| {
                    rows.into_iter()
                        .map(|(k, v, enabled, file)| {
                            let mut p = self.pair(k, v, kind, window, cx);
                            p.enabled = enabled && !p.key.read(cx).value().trim().is_empty();
                            if file.is_some() {
                                p.data_type = "file".into();
                            }
                            p.file = file;
                            p
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            self.cookies = rows.pop().unwrap_or_default();
            self.form = rows.pop().unwrap_or_default();
            self.headers = rows.pop().unwrap_or_default();
            self.params = rows.pop().unwrap_or_default();
            self.last_url = self.url.read(cx).value().to_string();
        }
        for (rows, kinds) in [
            &mut self.params,
            &mut self.headers,
            &mut self.form,
            &mut self.cookies,
        ]
        .into_iter()
        .zip(saved.kinds)
        {
            for (pair, kind) in rows.iter_mut().zip(kinds) {
                if ["string", "integer", "boolean", "number", "array", "file"]
                    .contains(&kind.as_str())
                {
                    pair.data_type = kind;
                }
            }
        }
        for (rows, descriptions) in [
            &mut self.params,
            &mut self.headers,
            &mut self.form,
            &mut self.cookies,
        ]
        .into_iter()
        .zip(saved.descriptions)
        {
            for (pair, description) in rows.iter_mut().zip(descriptions) {
                pair.description
                    .update(cx, |input, cx| input.set_value(description, window, cx));
            }
        }
        self.sync_url(window, cx);
        self.file = saved.upload.as_ref().map(|(_, p)| p.clone());
        if let Some((field, _)) = saved.upload {
            self.file_field
                .update(cx, |f, cx| f.set_value(field, window, cx));
        }
        self.result = None;
        self.error = "".into();
        cx.notify();
    }
    pub fn load_saved(&mut self, cx: &mut Context<Self>) {
        let revision = self.saved_revision;
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let path = crate::preferences::Preferences::path().map_err(|_| ())?;
                    let bytes = crate::app_store::load::<Vec<u8>>(
                        &path.with_file_name("http-requests.json"),
                        "http-requests",
                        8 * 1024 * 1024,
                        |v| v.len() <= 8 * 1024 * 1024,
                    )
                    .map_err(|_| ())?;
                    if bytes.is_empty() {
                        return Ok((
                            Vec::<SavedRequest>::new(),
                            extras::load_encrypted::<Vec<Environment>>(
                                "http-environments",
                                extras::ENV_ID,
                            )
                            .unwrap_or_default(),
                        ));
                    }
                    let text = turbodbn_services::password_protection::unprotect_document(
                        uuid::Uuid::from_u128(0xcde5f204bf234d74933e890d2404c1c8),
                        &bytes,
                    )
                    .map_err(|_| ())?;
                    let saved: Vec<SavedRequest> = serde_json::from_str(&text).map_err(|_| ())?;
                    if saved.len() > 50 {
                        return Err(());
                    }
                    let environments = extras::load_encrypted::<Vec<Environment>>(
                        "http-environments",
                        extras::ENV_ID,
                    )
                    .unwrap_or_default();
                    Ok((saved, environments))
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                if this.saved_revision == revision
                    && let Ok((saved, environments)) = result
                {
                    this.saved = saved;
                    this.environments = environments;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn log(&self, phase: crate::operation_log::Phase, cx: &mut Context<Self>) {
        let mut record = crate::operation_log::Record::new(
            self.task_id,
            crate::operation_log::Kind::Http,
            phase,
        );
        record.elapsed_ms = self.started.elapsed().as_millis() as u64;
        self.output
            .update(cx, |output, cx| output.operation(record, cx));
    }
    fn pair(
        &self,
        key: String,
        value: String,
        kind: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pair {
        let enabled = !key.trim().is_empty();
        let key = cx.new(|cx| InputState::new(window, cx).default_value(key));
        let masked = kind == 3
            || kind == 1
                && [
                    "authorization",
                    "cookie",
                    "x-api-key",
                    "proxy-authorization",
                ]
                .contains(&key.read(cx).value().to_ascii_lowercase().as_str());
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(masked)
                .default_value(value)
        });
        let mut subs = vec![];
        for input in [&key, &value] {
            subs.push(cx.subscribe_in(
                input,
                window,
                move |this, source, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let rows = match kind {
                            0 => &mut this.params,
                            1 => &mut this.headers,
                            3 => &mut this.cookies,
                            _ => &mut this.form,
                        };
                        if let Some(pair) = rows.iter_mut().find(|pair| &pair.key == source) {
                            let empty = pair.key.read(cx).value().trim().is_empty();
                            if empty != pair.key_was_empty {
                                pair.enabled = !empty;
                                pair.key_was_empty = empty;
                            }
                        }
                        if kind == 0 && !this.syncing {
                            this.sync_url(window, cx);
                        }
                        if kind == 1 {
                            for pair in &this.headers {
                                let masked = [
                                    "authorization",
                                    "cookie",
                                    "x-api-key",
                                    "proxy-authorization",
                                ]
                                .contains(&pair.key.read(cx).value().to_ascii_lowercase().as_str());
                                pair.value
                                    .update(cx, |value, cx| value.set_masked(masked, window, cx));
                            }
                        }
                        cx.notify();
                    }
                },
            ));
        }
        Pair {
            description: cx.new(|cx| {
                InputState::new(window, cx).placeholder(t(cx, "tools.http.variable_description"))
            }),
            data_type: "string".into(),
            enabled,
            key_was_empty: !enabled,
            file: None,
            key,
            value,
            _subs: subs,
        }
    }
    fn ensure_row(&mut self, kind: usize, window: &mut Window, cx: &mut Context<Self>) {
        let rows = match kind {
            0 => &self.params,
            1 => &self.headers,
            3 => &self.cookies,
            _ => &self.form,
        };
        if rows.is_empty() {
            let row = self.pair(String::new(), String::new(), kind, window, cx);
            match kind {
                0 => self.params.push(row),
                1 => self.headers.push(row),
                3 => self.cookies.push(row),
                _ => self.form.push(row),
            }
        }
    }
    fn sync_parameters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().to_string();
        if url == self.last_url {
            return;
        }
        self.last_url = url.clone();
        if url.is_empty() {
            self.params.clear();
            cx.notify();
            return;
        }
        if let Ok(parameters) = extras::draft_parameters(&url) {
            self.params = parameters
                .into_iter()
                .take(1000)
                .map(|(k, v)| self.pair(k, v, 0, window, cx))
                .collect();
        }
        cx.notify();
    }
    fn sync_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pairs = values(&self.params, cx);
        if let Ok(url) = extras::draft_url(self.url.read(cx).value().as_ref(), &pairs) {
            self.syncing = true;
            self.last_url = url.clone();
            self.url
                .update(cx, |input, cx| input.set_value(url, window, cx));
            self.syncing = false;
        }
    }
    fn confirm_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == "file"
            && self
                .form
                .iter()
                .filter(|p| p.enabled && !p.key.read(cx).value().is_empty())
                .any(|p| {
                    !valid_form_type(
                        &p.data_type,
                        p.value.read(cx).value().as_ref(),
                        p.file.is_some(),
                    )
                })
        {
            self.error = t(cx, "tools.http.form_invalid");
            cx.notify();
            return;
        }
        if matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS") {
            self.send(cx);
            return;
        }
        let signature = self.request_signature(cx);
        let owner = cx.entity().downgrade();
        crate::feedback::confirm(
            t(cx, "tools.http.confirm"),
            t(cx, "tools.http.confirm_body"),
            window,
            cx,
            move |_, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if this.request_signature(cx) == signature {
                        this.send(cx);
                    } else {
                        this.error = t(cx, "tools.http.changed");
                        cx.notify();
                    }
                });
            },
        );
    }
    fn request_signature(&self, cx: &App) -> String {
        serde_json::to_string(&(
            &self.method,
            self.environments.get(self.environment),
            self.url.read(cx).value().to_string(),
            values(&self.headers, cx),
            &self.mode,
            self.body.read(cx).value().to_string(),
            values(&self.form, cx),
            &self.file,
            self.form
                .iter()
                .filter_map(|p| p.file.as_ref())
                .collect::<Vec<_>>(),
            values(&self.cookies, cx),
            self.file_field.read(cx).value().to_string(),
        ))
        .unwrap_or_default()
    }
    fn send(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = "".into();
        let mut request_headers = values(&self.headers, cx);
        let cookies = values(&self.cookies, cx);
        if !cookies.is_empty() {
            if request_headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            {
                self.busy = false;
                self.error = t(cx, "tools.http.cookie_conflict");
                cx.notify();
                return;
            }
            if cookies
                .iter()
                .any(|(k, v)| k.contains([';', '\r', '\n', '=']) || v.contains([';', '\r', '\n']))
            {
                self.busy = false;
                self.error = t(cx, "tools.http.invalid");
                cx.notify();
                return;
            }
            request_headers.push((
                "Cookie".into(),
                cookies
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        let mut request = engine::Request {
            files: self
                .form
                .iter()
                .filter(|p| p.enabled && !p.key.read(cx).value().trim().is_empty())
                .filter_map(|p| {
                    p.file
                        .clone()
                        .map(|file| (p.key.read(cx).value().to_string(), file))
                })
                .collect(),
            method: self.method.clone(),
            url: self.url.read(cx).value().to_string(),
            headers: request_headers,
            mode: self.mode.clone(),
            body: self.body.read(cx).value().to_string(),
            fields: values(&self.form, cx),
            file: if self.mode == "binary" {
                self.file
                    .clone()
                    .map(|path| (self.file_field.read(cx).value().to_string(), path))
            } else {
                None
            },
        };
        if let Err(name) = self.resolve_request(&mut request, cx) {
            self.error = crate::locale::tr(cx, "tools.http.variable_missing", &[("name", &name)]);
            cx.notify();
            return;
        }
        self.task_id = uuid::Uuid::new_v4();
        self.started = std::time::Instant::now();
        self.log(crate::operation_log::Phase::Started, cx);
        self.sequence += 1;
        let sequence = self.sequence;
        self.busy = true;
        self.result = None;
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        self.sent_snapshot = None;
        let history_request = HistoryRequest::new(&request, &self.remark.read(cx).value());
        self.json_tree
            .update(cx, |tree, cx| tree.set_pretty(String::new(), cx));
        let handle = self.window;
        let output = self.response.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                output.update(cx, |o, cx| o.set_value("", window, cx))
            });
        });
        self.task = Some(cx.spawn(async move |owner, cx| {
            let (snapshot, result) = cx
                .background_executor()
                .spawn(async move {
                    let snapshot = ActualRequest::new(&request);
                    (snapshot, engine::send(request, cancel))
                })
                .await;
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if sequence != this.sequence {
                        return;
                    }
                    this.busy = false;
                    this.sent_snapshot = Some(snapshot);
                    this.log(
                        if this.cancel.load(Ordering::Relaxed) {
                            crate::operation_log::Phase::Cancelled
                        } else if result.is_ok() {
                            crate::operation_log::Phase::Succeeded
                        } else {
                            crate::operation_log::Phase::Failed
                        },
                        cx,
                    );
                    if this.cancel.load(Ordering::Relaxed) {
                        this.error = t(cx, "tools.http.cancelled");
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(response) => {
                            this.view = if response.content_type.contains("json") {
                                1
                            } else if response.content_type.contains("xml") {
                                2
                            } else {
                                0
                            };
                            if let Some(mut entry) = history_request {
                                entry.status = response.status;
                                entry.elapsed = response.elapsed_ms;
                                this.history.insert(0, entry);
                                this.history.truncate(50);
                            }
                            this.result = Some(response);
                            this.update_response(window, cx);
                        }
                        Err(error) => {
                            this.error = crate::locale::message(cx, &error);
                            crate::feedback::error(this.error.clone(), cx);
                        }
                    }
                    cx.notify();
                });
            });
        }));
        cx.notify();
    }
    fn update_response(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view == 7 {
            self.response.update(cx, |input, cx| {
                input.set_value(
                    self.documentation_tree.read(cx).text().to_owned(),
                    window,
                    cx,
                )
            });
            return;
        }
        if self.view == 6 {
            let text = self
                .sent_snapshot
                .as_ref()
                .map(ActualRequest::copy_text)
                .unwrap_or_default();
            self.response
                .update(cx, |input, cx| input.set_value(text, window, cx));
            return;
        }
        let Some(result) = &self.result else {
            return;
        };
        let text = match self.view {
            1 => serde_json::from_str::<serde_json::Value>(&result.body)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or_else(|| result.body.clone()),
            2 => format_xml(&result.body),
            3 => engine::safe_html(&result.body),
            5 => result
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| mask_cookie(v))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => result.body.clone(),
        };
        if self.view == 1 {
            self.json_tree
                .update(cx, |tree, cx| tree.set_pretty(text.clone(), cx));
        }
        self.response
            .update(cx, |input, cx| input.set_value(text, window, cx));
        let cookie_view = self.view == 5;
        self.response_headers.update(cx, |table, cx| {
            *table.delegate_mut() = crate::query_grid::QueryGrid::new(
                turbodbn_services::database::workbench::Rows {
                    columns: if cookie_view {
                        vec![
                            "Name", "Value", "Domain", "Path", "Expires", "Secure", "HttpOnly",
                        ]
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                    } else {
                        vec![
                            t(cx, "tools.http.header").to_string(),
                            t(cx, "tools.http.value").to_string(),
                        ]
                    },
                    values: if cookie_view {
                        result
                            .headers
                            .iter()
                            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                            .map(|(_, v)| cookie_row(v))
                            .collect()
                    } else {
                        result
                            .headers
                            .iter()
                            .map(|(k, v)| vec![Some(k.clone()), Some(v.clone())])
                            .collect()
                    },
                },
                0,
            );
            table.refresh(cx);
        });
    }
    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(cx, "tools.http.file")),
        });
        cx.spawn_in(window, async move |owner, cx| {
            if let Ok(Ok(Some(paths))) = files.await
                && let Some(file) = paths.first()
            {
                let _ = owner.update(cx, |this, cx| {
                    this.file = Some(file.clone());
                    cx.notify();
                });
            }
        })
        .detach();
    }
    fn bulk_edit(&mut self, kind: usize, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::WindowExt;
        let pairs = match kind {
            0 => &self.params,
            1 => &self.headers,
            3 => &self.cookies,
            _ => &self.form,
        };
        let rows = pairs.iter().filter(|pair| {
            pair.enabled && pair.file.is_none() && !pair.key.read(cx).value().is_empty()
        });
        let mut writer = csv::Writer::from_writer(Vec::new());
        for pair in rows {
            let _ = writer.write_record([
                pair.key.read(cx).value().as_ref(),
                pair.data_type.as_str(),
                pair.value.read(cx).value().as_ref(),
            ]);
        }
        let text = String::from_utf8(writer.into_inner().unwrap_or_default()).unwrap_or_default();
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .default_value(text)
        });
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let field = field.clone();
            let owner = owner.clone();
            dialog
                .title(t(cx, "tools.http.bulk"))
                .w(px(650.))
                .child(t(cx, "tools.http.bulk_hint"))
                .child(crate::feedback::editable_multiline(&field, false, cx).h(px(300.)))
                .footer(move |_, _, _, cx| {
                    let field = field.clone();
                    let owner = owner.clone();
                    vec![
                        crate::feedback::footer_actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("apply-bulk-pairs")
                                    .primary()
                                    .label(t(cx, "feedback.confirm"))
                                    .on_click(move |_, window, cx| {
                                        match parse_pairs(field.read(cx).value().as_ref()) {
                                            Ok(rows) => {
                                                let preview = rows
                                                    .iter()
                                                    .take(50)
                                                    .map(|(name, kind, _)| {
                                                        format!("{name}  ·  {kind}")
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join("\n");
                                                let owner = owner.clone();
                                                crate::feedback::confirm_preview(
                                                    t(cx, "tools.http.bulk"),
                                                    preview,
                                                    window,
                                                    cx,
                                                    move |window, cx| {
                                                        let _ = owner.update(cx, |this, cx| {
                                                            let rows = rows
                                                                .iter()
                                                                .cloned()
                                                                .map(|(k, data_type, v)| {
                                                                    let mut pair = this.pair(
                                                                        k, v, kind, window, cx,
                                                                    );
                                                                    pair.data_type = data_type;
                                                                    pair
                                                                })
                                                                .collect();
                                                            match kind {
                                                                0 => {
                                                                    this.params = rows;
                                                                    this.sync_url(window, cx);
                                                                }
                                                                1 => this.headers = rows,
                                                                3 => this.cookies = rows,
                                                                _ => {
                                                                    this.form.retain(|pair| {
                                                                        pair.file.is_some()
                                                                    });
                                                                    this.form.extend(rows);
                                                                }
                                                            }
                                                            cx.notify();
                                                        });
                                                    },
                                                );
                                            }
                                            Err(line) => crate::feedback::error(
                                                crate::locale::tr(
                                                    cx,
                                                    "tools.http.bulk_row",
                                                    &[("line", &line.to_string())],
                                                ),
                                                cx,
                                            ),
                                        }
                                    }),
                            )
                            .into_any_element(),
                    ]
                })
        });
    }
    fn pairs(&self, kind: usize, cx: &mut Context<Self>) -> AnyElement {
        let pairs = match kind {
            0 => &self.params,
            1 => &self.headers,
            3 => &self.cookies,
            _ => &self.form,
        };
        let mut list =
            div().v_flex().gap_1().child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(t(cx, "tools.http.key"))
                    .child(t(cx, "tools.http.type"))
                    .child(t(cx, "tools.http.value"))
                    .child(
                        Button::new("bulk-pairs")
                            .ghost()
                            .label(t(cx, "tools.http.bulk"))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.bulk_edit(kind, window, cx)
                            })),
                    ),
            );
        for (i, pair) in pairs.iter().enumerate() {
            list = list.child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(
                        gpui_component::checkbox::Checkbox::new(("pair-enabled", i))
                            .checked(pair.enabled)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, enabled: &bool, window, cx| {
                                let pairs = match kind {
                                    0 => &mut this.params,
                                    1 => &mut this.headers,
                                    3 => &mut this.cookies,
                                    _ => &mut this.form,
                                };
                                pairs[i].enabled = *enabled;
                                if kind == 0 {
                                    this.sync_url(window, cx);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Input::new(&pair.key)
                            .cleanable(true)
                            .disabled(self.busy)
                            .w(px(240.)),
                    )
                    .when(kind == 1, |row| {
                        row.child(
                            Button::new(("header-suggestions", i))
                                .ghost()
                                .icon(IconName::ChevronDown)
                                .dropdown_menu({
                                    let field = pair.key.clone();
                                    move |mut menu, window, cx| {
                                        let names = [
                                            "Accept",
                                            "Accept-Charset",
                                            "Accept-Encoding",
                                            "Accept-Language",
                                            "Access-Control-Request-Headers",
                                            "Access-Control-Request-Method",
                                            "Authorization",
                                            "Cache-Control",
                                            "Content-MD5",
                                            "Content-Length",
                                            "Content-Transfer-Encoding",
                                            "Content-Type",
                                            "Cookie",
                                            "Date",
                                            "Expect",
                                            "From",
                                            "Host",
                                            "If-Match",
                                            "If-Modified-Since",
                                            "If-None-Match",
                                            "If-Range",
                                            "If-Unmodified-Since",
                                            "Keep-Alive",
                                            "Max-Forwards",
                                            "Origin",
                                            "Pragma",
                                            "Proxy-Authorization",
                                            "Range",
                                            "Referer",
                                            "TE",
                                            "Trailer",
                                            "Transfer-Encoding",
                                            "Upgrade",
                                            "User-Agent",
                                            "Via",
                                            "Warning",
                                            "X-Requested-With",
                                            "X-Do-Not-Track",
                                            "DNT",
                                            "x-api-key",
                                            "X-Request-ID",
                                        ];
                                        for name in names {
                                            let field = field.clone();
                                            menu = menu.item(
                                                PopupMenuItem::new(
                                                    if [
                                                        "Host",
                                                        "Content-Length",
                                                        "Transfer-Encoding",
                                                    ]
                                                    .contains(&name)
                                                    {
                                                        format!(
                                                            "{name} · {}",
                                                            t(cx, "tools.http.managed")
                                                        )
                                                    } else {
                                                        name.to_string()
                                                    },
                                                )
                                                .disabled(
                                                    ["Host", "Content-Length", "Transfer-Encoding"]
                                                        .contains(&name),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    field.update(cx, |f, cx| {
                                                        f.set_value(name, window, cx)
                                                    })
                                                }),
                                            );
                                        }
                                        menu.max_h(px(300.)).searchable(
                                            t(cx, "tools.search"),
                                            names.iter().map(|s| s.to_string()).collect(),
                                            window,
                                            cx,
                                        )
                                    }
                                }),
                        )
                    })
                    .when(kind == 0 || kind == 2 && self.mode != "file", |row| {
                        row.child(div().w(px(68.)).truncate().child(pair.data_type.clone()))
                    })
                    .when(kind == 2 && self.mode == "file", |row| {
                        row.child(
                            Button::new(("form-field-type", i))
                                .ghost()
                                .label(pair.data_type.clone())
                                .disabled(self.busy)
                                .dropdown_menu({
                                    let owner = cx.entity();
                                    move |mut menu, _, _| {
                                        for kind in [
                                            "string", "integer", "boolean", "number", "array",
                                            "file",
                                        ] {
                                            let owner = owner.clone();
                                            menu = menu.item(PopupMenuItem::new(kind).on_click(
                                                move |_, _, cx| {
                                                    owner.update(cx, |this, cx| {
                                                        this.form[i].data_type = kind.into();
                                                        if kind != "file" {
                                                            this.form[i].file = None;
                                                        }
                                                        cx.notify();
                                                    })
                                                },
                                            ));
                                        }
                                        menu
                                    }
                                }),
                        )
                    })
                    .when(
                        kind == 2 && self.mode == "file" && pair.data_type == "file",
                        |row| {
                            row.child(
                                Button::new(("field-file", i))
                                    .ghost()
                                    .label(
                                        pair.file
                                            .as_ref()
                                            .and_then(|p| p.file_name())
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| {
                                                t(cx, "tools.http.file").to_string()
                                            }),
                                    )
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let key = this.form[i].key.entity_id();
                                        let paths = cx.prompt_for_paths(PathPromptOptions {
                                            files: true,
                                            directories: false,
                                            multiple: false,
                                            prompt: Some(t(cx, "tools.http.file")),
                                        });
                                        cx.spawn_in(window, async move |owner, cx| {
                                            if let Ok(Ok(Some(paths))) = paths.await
                                                && let Some(path) = paths.first()
                                            {
                                                let _ = owner.update(cx, |this, cx| {
                                                    if let Some(pair) = this
                                                        .form
                                                        .iter_mut()
                                                        .find(|p| p.key.entity_id() == key)
                                                    {
                                                        pair.file = Some(path.clone());
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .detach();
                                    })),
                            )
                        },
                    )
                    .when(
                        !(kind == 2 && self.mode == "file" && pair.data_type == "file"),
                        |row| {
                            row.child(
                                Input::new(&pair.value)
                                    .cleanable(true)
                                    .disabled(self.busy)
                                    .w(px(440.)),
                            )
                        },
                    )
                    .when(
                        (kind == 0 || kind == 2)
                            && !pair.key.read(cx).value().trim().is_empty()
                            && pair.data_type != "file",
                        |row| {
                            let target = pair.value.clone();
                            row.child(
                                Button::new(("sign-http-field", i))
                                    .small()
                                    .ghost()
                                    .icon(IconName::SquareTerminal)
                                    .tooltip(t(cx, "tools.http.sign"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.sign_field(kind, target.clone(), window, cx)
                                    })),
                            )
                        },
                    )
                    .child({
                        let field = pair.description.clone();
                        Button::new(("edit-http-field-description", i))
                            .small()
                            .ghost()
                            .icon(IconName::File)
                            .tooltip(if field.read(cx).value().is_empty() {
                                t(cx, "tools.http.variable_description")
                            } else {
                                field.read(cx).value()
                            })
                            .on_click(move |_, window, cx| {
                                let field = field.clone();
                                window.open_dialog(cx, move |dialog, _, cx| {
                                    dialog
                                        .title(t(cx, "tools.http.variable_description"))
                                        .child(Input::new(&field).cleanable(true))
                                        .footer(|_, _, _, cx| {
                                            vec![
                                                crate::feedback::footer_actions()
                                                    .child(crate::feedback::close_button(cx))
                                                    .into_any_element(),
                                            ]
                                        })
                                });
                            })
                    })
                    .child(
                        Button::new(("remove-pair", i))
                            .ghost()
                            .icon(IconName::Minus)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                match kind {
                                    0 => {
                                        this.params.remove(i);
                                        this.sync_url(window, cx);
                                    }
                                    1 => {
                                        this.headers.remove(i);
                                    }
                                    3 => {
                                        this.cookies.remove(i);
                                    }
                                    _ => {
                                        this.form.remove(i);
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        list.child(
            Button::new("add-http-pair")
                .ghost()
                .icon(IconName::Plus)
                .label(t(cx, "tools.http.add"))
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut pair = this.pair(String::new(), String::new(), kind, window, cx);
                    pair.enabled = true;
                    match kind {
                        0 => this.params.push(pair),
                        1 => this.headers.push(pair),
                        3 => this.cookies.push(pair),
                        _ => this.form.push(pair),
                    }
                    cx.notify();
                })),
        )
        .into_any_element()
    }
}
fn values(pairs: &[Pair], cx: &App) -> Vec<(String, String)> {
    pairs
        .iter()
        .filter(|p| p.enabled && p.data_type != "file")
        .filter_map(|p| {
            let key = p.key.read(cx).value().to_string();
            (!key.trim().is_empty()).then(|| (key, p.value.read(cx).value().to_string()))
        })
        .collect()
}
fn format_xml(text: &str) -> String {
    if roxmltree::Document::parse(text).is_err() {
        return text.into();
    }
    let mut reader = quick_xml::Reader::from_str(text);
    let mut writer = quick_xml::Writer::new_with_indent(Vec::new(), b' ', 2);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(event) => {
                if writer.write_event(event).is_err() {
                    return text.into();
                }
            }
            Err(_) => return text.into(),
        }
    }
    String::from_utf8(writer.into_inner()).unwrap_or_else(|_| text.into())
}
impl Render for HttpTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for kind in 0..4 {
            self.ensure_row(kind, window, cx);
        }
        let owner = cx.entity();
        let mut header = div()
            .h_flex()
            .gap_2()
            .child(
                Button::new("http-method")
                    .label(self.method.clone())
                    .disabled(self.busy)
                    .dropdown_menu(move |mut menu, _, _| {
                        for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] {
                            let owner = owner.clone();
                            menu =
                                menu.item(PopupMenuItem::new(method).on_click(move |_, _, cx| {
                                    owner.update(cx, |this, cx| {
                                        this.method = method.into();
                                        cx.notify();
                                    })
                                }));
                        }
                        menu
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .child(Input::new(&self.url).cleanable(true).disabled(self.busy)),
            )
            .child(
                Button::new("send-http")
                    .primary()
                    .label(t(cx, "tools.http.send"))
                    .loading(self.busy)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_send(window, cx))),
            );
        if self.busy {
            header = header.child(
                Button::new("cancel-http")
                    .label(t(cx, "tools.cancel"))
                    .disabled(self.cancel.load(Ordering::Relaxed))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel.store(true, Ordering::Relaxed);
                        this.error = t(cx, "tools.http.cancelled");
                        cx.notify();
                    })),
            );
        }
        let management = div()
            .h_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .gap_1()
                    .when(self.remark_editing, |row| {
                        row.child(Input::new(&self.remark).cleanable(true).flex_1())
                    })
                    .when(!self.remark_editing, |row| {
                        row.child(div().truncate().font_semibold().child(
                            if self.remark.read(cx).value().is_empty() {
                                t(cx, "tools.http.remark")
                            } else {
                                self.remark.read(cx).value()
                            },
                        ))
                    })
                    .child(
                        Button::new("edit-request-note")
                            .small()
                            .ghost()
                            .icon(if self.remark_editing {
                                gpui_component::Icon::from(IconName::Check)
                            } else {
                                gpui_component::Icon::default().path("icons/note-edit-mode.svg")
                            })
                            .tooltip(t(cx, "tools.http.remark"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.remark_editing = !this.remark_editing;
                                if this.remark_editing {
                                    this.remark.read(cx).focus_handle(cx).focus(window);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(self.environment_button(cx))
            .child(
                Button::new("new-request")
                    .icon(IconName::Plus)
                    .label(t(cx, "tools.http.new"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.method = "GET".into();
                        this.group.clear();
                        this.saved_target = None;
                        this.documentation = RequestDocumentation::default();
                        this.remark_editing = false;
                        this.remark
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        this.mode = "none".into();
                        this.url.update(cx, |f, cx| f.set_value("", window, cx));
                        this.body.update(cx, |f, cx| f.set_value("", window, cx));
                        this.headers.clear();
                        this.form.clear();
                        this.params.clear();
                        this.cookies.clear();
                        this.file = None;
                        this.result = None;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("save-http-request")
                    .icon(gpui_component::Icon::default().path("icons/note-save.svg"))
                    .label(t(cx, "tools.http.save"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.save_dialog(window, cx))),
            );
        let header = div()
            .v_flex()
            .w_full()
            .gap_2()
            .child(management)
            .child(header.w_full());
        let mut request = div().v_flex().w_full().gap_2().pt_2().child(
            div()
                .h_flex()
                .gap_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .pb_1()
                .children(
                    [
                        (0, "tools.http.params"),
                        (1, "tools.http.headers"),
                        (2, "tools.http.body"),
                        (3, "tools.http.cookies"),
                    ]
                    .into_iter()
                    .map(|(tab, key)| {
                        Button::new(("http-tab", tab))
                            .ghost()
                            .label(format!(
                                "{} {}",
                                t(cx, key),
                                match tab {
                                    0 => values(&self.params, cx).len(),
                                    1 => values(&self.headers, cx).len(),
                                    3 => values(&self.cookies, cx).len(),
                                    _ => usize::from(!self.body.read(cx).value().is_empty()),
                                }
                            ))
                            .when(self.tab == tab, |b| {
                                b.custom(
                                    gpui_component::button::ButtonCustomVariant::new(cx)
                                        .color(cx.theme().primary.opacity(0.14))
                                        .foreground(cx.theme().primary)
                                        .hover(cx.theme().primary.opacity(0.18))
                                        .active(cx.theme().primary.opacity(0.22)),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tab = tab;
                                cx.notify();
                            }))
                    }),
                ),
        );
        if self.tab != 2 {
            if self.tab == 1 {
                request = request.child(
                    Button::new("auto-headers")
                        .ghost()
                        .label(t(cx, "tools.http.auto_headers"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_auto = !this.show_auto;
                            cx.notify();
                        })),
                );
                if self.show_auto {
                    let host = reqwest::Url::parse(self.url.read(cx).value().as_ref())
                        .ok()
                        .and_then(|u| {
                            u.host_str().map(|h| {
                                if let Some(p) = u.port() {
                                    format!("{h}:{p}")
                                } else {
                                    h.to_string()
                                }
                            })
                        })
                        .unwrap_or_default();
                    request = request.child(format!(
                        "Host: {host}\nContent-Type: {}",
                        values(&self.headers, cx)
                            .into_iter()
                            .find(|(key, _)| key.eq_ignore_ascii_case("content-type"))
                            .map(|(_, value)| value)
                            .unwrap_or_else(|| {
                                if self.mode == "file" {
                                    "multipart/form-data (boundary generated)".into()
                                } else {
                                    engine::default_content_type(&self.mode)
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| t(cx, "tools.http.unset").to_string())
                                }
                            })
                    ));
                }
            }
            request = request.child(self.pairs(self.tab, cx));
        } else {
            let mut modes = div().h_flex().gap_2();
            for mode in ["none", "json", "xml", "form", "file", "binary", "raw"] {
                modes = modes.child(
                    Button::new(SharedString::from(format!("body-{mode}")))
                        .ghost()
                        .label(match mode {
                            "json" => "JSON",
                            "xml" => "XML",
                            "form" => "x-www-form-urlencoded",
                            "file" => "form-data",
                            "binary" => "Binary",
                            "raw" => "Text",
                            _ => "none",
                        })
                        .when(self.mode == mode, |b| {
                            b.custom(
                                gpui_component::button::ButtonCustomVariant::new(cx)
                                    .color(cx.theme().primary.opacity(0.14))
                                    .foreground(cx.theme().primary)
                                    .hover(cx.theme().primary.opacity(0.18))
                                    .active(cx.theme().primary.opacity(0.22)),
                            )
                        })
                        .disabled(self.busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mode = mode.into();
                            this.body.update(cx, |body, cx| {
                                body.set_highlighter(
                                    if mode == "json" {
                                        "json"
                                    } else if mode == "xml" {
                                        "xml"
                                    } else {
                                        "text"
                                    },
                                    cx,
                                )
                            });
                            cx.notify();
                        })),
                );
            }
            request = request.child(modes.border_b_1().border_color(cx.theme().border).pb_1());
            if matches!(self.mode.as_str(), "json" | "xml" | "raw") {
                request = request.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            Button::new("format-http-body")
                                .ghost()
                                .label(t(cx, "tools.http.format"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let text = this.body.read(cx).value().to_string();
                                    let formatted = if this.mode == "json" {
                                        serde_json::from_str::<serde_json::Value>(&text)
                                            .ok()
                                            .and_then(|v| serde_json::to_string_pretty(&v).ok())
                                    } else if this.mode == "xml" {
                                        Some(format_xml(&text))
                                    } else {
                                        Some(text)
                                    };
                                    if let Some(value) = formatted {
                                        this.body.update(cx, |input, cx| {
                                            let n = input.value().encode_utf16().count();
                                            input.replace_text_in_range(
                                                Some(0..n),
                                                &value,
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                })),
                        )
                        .child(
                            Button::new("http-body-wrap")
                                .ghost()
                                .label(t(cx, "tools.http.wrap"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.body
                                        .update(cx, |f, cx| f.set_soft_wrap(true, window, cx));
                                })),
                        )
                        .child(div().flex_1())
                        .when(!self.body.read(cx).value().is_empty(), |row| {
                            row.child(
                                Button::new("clear-http-body")
                                    .ghost()
                                    .icon(IconName::CircleX)
                                    .tooltip(t(cx, "notes.clear_content"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.body.update(cx, |input, cx| {
                                            input.set_value("", window, cx);
                                        });
                                    })),
                            )
                        }),
                );
            }
            request = match self.mode.as_str() {
                "json" | "xml" | "raw" => request.child(
                    Input::new(&self.body)
                        .disabled(self.busy)
                        .w(px((self.request_width - 24.).max(180.)))
                        .h(px((self.request_height - 150.).max(140.))),
                ),
                "form" => request.child(self.pairs(2, cx)),
                "file" => request
                    .child(self.pairs(2, cx))
                    .child(t(cx, "tools.http.form_types")),
                "binary" => {
                    let label = self
                        .file
                        .as_ref()
                        .and_then(|f| f.file_name())
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_else(|| t(cx, "tools.http.file").to_string());
                    request.child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(Input::new(&self.file_field).cleanable(true).w(px(160.)))
                            .child(
                                Button::new("pick-http-file")
                                    .label(label)
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_file(window, cx)
                                    })),
                            ),
                    )
                }
                _ => request,
            };
        }
        let mut response = div().v_flex().size_full().min_h_0().gap_2();
        if let Some(result) = &self.result {
            response = response.child(format!(
                "{} {} · {} ms · {} B",
                result.status, result.reason, result.elapsed_ms, result.bytes
            ));
        }
        if !self.error.is_empty() {
            response = response.child(self.error.clone());
        }
        response = response.child(
            div()
                .h_flex()
                .gap_2()
                .children(
                    [
                        (0, "tools.http.raw"),
                        (1, "tools.http.json"),
                        (2, "tools.http.xml"),
                        (3, "tools.http.web"),
                        (4, "tools.http.headers"),
                        (5, "tools.http.cookies"),
                        (6, "tools.http.actual"),
                        (7, "tools.http.documentation"),
                    ]
                    .into_iter()
                    .filter(|(view, _)| *view != 7 || self.documentation.has_content())
                    .map(|(view, key)| {
                        Button::new(("response-view", view))
                            .ghost()
                            .label(t(cx, key))
                            .when(self.view == view, |b| {
                                b.custom(
                                    gpui_component::button::ButtonCustomVariant::new(cx)
                                        .color(cx.theme().primary.opacity(0.14))
                                        .foreground(cx.theme().primary)
                                        .hover(cx.theme().primary.opacity(0.18))
                                        .active(cx.theme().primary.opacity(0.22)),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.view = view;
                                this.update_response(window, cx);
                                cx.notify();
                            }))
                    }),
                )
                .child(
                    Button::new("copy-http-response")
                        .ghost()
                        .icon(IconName::Copy)
                        .label(t(cx, "tools.copy"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                this.response.read(cx).value().to_string(),
                            ));
                        })),
                ),
        );
        if self.view == 7 {
            response = response.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.documentation_tree.clone()),
            );
        } else if self.view == 6 {
            if let Some(actual) = &self.sent_snapshot {
                response = response.child(actual.render(cx));
            }
        } else if self.view == 1 {
            response = response.child(div().flex_1().min_h_0().child(self.json_tree.clone()));
        } else if matches!(self.view, 4 | 5) {
            response = response.child(Table::new(&self.response_headers));
        } else {
            if self.view == 3 {
                response = response.child(t(cx, "tools.http.web_hint"));
            }
            if self.view == 3 {
                response = response.child(
                    gpui_component::text::TextView::html(
                        ("http-web", cx.entity_id()),
                        self.response.read(cx).value().to_string(),
                        window,
                        cx,
                    )
                    .selectable(true)
                    .scrollable(true),
                );
            } else {
                response = response.child(Input::new(&self.response).disabled(true).size_full());
            }
        }
        let measure_owner = cx.entity().downgrade();
        let measure = gpui::canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let owner = measure_owner.clone();
                cx.defer(move |cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if (this.request_width - width).abs() > 1.
                            || (this.request_height - height).abs() > 1.
                        {
                            this.request_width = width;
                            this.request_height = height;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let content = div()
            .relative()
            .v_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                v_resizable(("http-layout", cx.entity_id()))
                    .child(
                        resizable_panel().size(px(420.)).child(
                            div()
                                .relative()
                                .v_flex()
                                .size_full()
                                .min_w_0()
                                .min_h_0()
                                .child(measure)
                                .child(header)
                                .child(
                                    div()
                                        .id("http-request-scroll")
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .min_w_0()
                                        .track_scroll(&self.scroll)
                                        .overflow_y_scroll()
                                        .child(request),
                                ),
                        ),
                    )
                    .child(resizable_panel().child(response)),
            );
        let history = div()
            .v_flex()
            .w(px(230.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .justify_start()
            .overflow_hidden()
            .border_l_1()
            .border_color(cx.theme().border)
            .p_2()
            .gap_2()
            .child(self.history_tabs(cx).flex_shrink_0())
            .child(
                div()
                    .id("request-history")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.history_scroll)
                    .overflow_y_scroll()
                    .child(if self.show_saved {
                        self.saved_tree(cx)
                    } else {
                        self.history_tree(cx)
                    }),
            );
        div()
            .flex()
            .flex_row()
            .items_start()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(content)
            .child(history)
    }
}

fn parse_pairs(text: &str) -> Result<Vec<(String, String, String)>, usize> {
    if text.len() > 4 * 1024 * 1024 {
        return Err(1);
    }
    let lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty());
    if lines.clone().all(|(_, line)| {
        line.split_once('=')
            .is_some_and(|(key, _)| !key.contains(','))
    }) {
        return lines
            .take(1001)
            .map(|(index, line)| {
                let (key, value) = line.split_once('=').ok_or(index + 1)?;
                if index >= 1000 || key.trim().is_empty() {
                    return Err(index + 1);
                }
                Ok((key.trim().into(), "string".into(), value.into()))
            })
            .collect();
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    reader
        .records()
        .enumerate()
        .map(|(index, record)| {
            let record = record.map_err(|error| {
                error
                    .position()
                    .map_or(index + 1, |pos| pos.line() as usize)
            })?;
            let line = record
                .position()
                .map_or(index + 1, |pos| pos.line() as usize);
            if index >= 1000 || !matches!(record.len(), 2 | 3) || record[0].trim().is_empty() {
                return Err(line);
            }
            let data_type = if record.len() == 3 {
                record[1].trim()
            } else {
                "string"
            };
            if !["string", "number", "boolean", "integer", "array"].contains(&data_type) {
                return Err(line);
            }
            Ok((
                record[0].into(),
                data_type.into(),
                record[record.len() - 1].into(),
            ))
        })
        .collect()
}
fn mask_cookie(value: &str) -> String {
    let (pair, attributes) = value.split_once(';').unwrap_or((value, ""));
    let name = pair.split('=').next().unwrap_or("");
    format!("{name}=***;{attributes}")
}
fn cookie_row(value: &str) -> Vec<Option<String>> {
    let mut parts = value.split(';');
    let name = parts.next().unwrap_or("").split('=').next().unwrap_or("");
    let attrs = parts.map(str::trim).collect::<Vec<_>>();
    let attr = |key: &str| {
        attrs
            .iter()
            .find_map(|a| {
                a.split_once('=')
                    .filter(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(_, v)| v.to_string())
            })
            .unwrap_or_default()
    };
    vec![
        Some(name.into()),
        Some("***".into()),
        Some(attr("Domain")),
        Some(attr("Path")),
        Some(attr("Expires")),
        Some(
            attrs
                .iter()
                .any(|a| a.eq_ignore_ascii_case("Secure"))
                .to_string(),
        ),
        Some(
            attrs
                .iter()
                .any(|a| a.eq_ignore_ascii_case("HttpOnly"))
                .to_string(),
        ),
    ]
}

fn valid_form_type(kind: &str, text: &str, has_file: bool) -> bool {
    match kind {
        "file" => has_file,
        "integer" => text.parse::<i128>().is_ok(),
        "number" => text.parse::<f64>().is_ok_and(f64::is_finite),
        "boolean" => matches!(text, "true" | "false"),
        "array" => serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_array()),
        _ => true,
    }
}

#[cfg(test)]
mod workbench_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn typed_form_validation_does_not_coerce_values() {
        assert!(valid_form_type("integer", "12", false));
        assert!(!valid_form_type("integer", "12.1", false));
        assert!(valid_form_type("boolean", "false", false));
        assert!(!valid_form_type("boolean", "1", false));
        assert!(valid_form_type("array", "[1,2]", false));
        assert!(!valid_form_type("array", "{}", false));
        assert!(!valid_form_type("number", "NaN", false));
        assert!(!valid_form_type("file", "", false));
        assert!(valid_form_type("file", "", true));
    }
    #[::core::prelude::v1::test]
    fn bulk_preserves_csv_and_empty_values() {
        assert_eq!(
            parse_pairs("a=1\nb=\na=2").unwrap(),
            vec![
                ("a".into(), "string".into(), "1".into()),
                ("b".into(), "string".into(), "".into()),
                ("a".into(), "string".into(), "2".into())
            ]
        );
        assert_eq!(
            parse_pairs("a,\"with,comma\"\nb,\"multi\nline\"\n").unwrap()[1].2,
            "multi\nline"
        );
        assert!(parse_pairs("a,b,c").is_err());
    }
    #[::core::prelude::v1::test]
    fn actual_snapshot_redacts_credentials_and_queries() {
        let request = engine::Request {
            method: "POST".into(),
            url: "https://example.test/?token=fixture-token".into(),
            headers: vec![("Authorization".into(), "fixture-auth".into())],
            body: "fixture-body".into(),
            mode: "json".into(),
            ..Default::default()
        };
        let text = ActualRequest::new(&request).copy_text();
        assert!(!text.contains("fixture-token"));
        assert!(!text.contains("fixture-auth"));
        assert!(!text.contains("fixture-body"));
        assert!(text.contains("POST"));
    }
    #[::core::prelude::v1::test]
    fn cookies_keep_attributes_but_mask_values() {
        let row = cookie_row("sid=fixture-cookie; Domain=example.test; Path=/; HttpOnly; Secure");
        assert_eq!(row[0].as_deref(), Some("sid"));
        assert_eq!(row[1].as_deref(), Some("***"));
        assert_eq!(row[2].as_deref(), Some("example.test"));
        assert_eq!(row[5].as_deref(), Some("true"));
    }
}
