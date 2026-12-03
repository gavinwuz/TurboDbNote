use super::*;
use crate::database::SavedConnection;
use turbodbn_services::{
    database::{
        Operation, OperationKind, OperationResult,
        notebook_query::{GridAction, GridSource, Plan, ResultPage},
    },
    mysql::{Event, Session},
};
use uuid::Uuid;

pub(super) struct NotebookContext {
    pub(super) saved: SavedConnection,
    pub access_mode: turbodbn_services::access_mode::AccessMode,
    pub(super) plan: Plan,
    confirmed: bool,
    pub source: GridSource,
    pub(super) redis_pages: std::collections::BTreeMap<usize, String>,
    pub stale: bool,
    pub page_only: bool,
    pub compact: bool,
    show_details: bool,
    pub(super) ticket: Option<Uuid>,
    pub(super) started: std::time::Instant,
    session: Option<Session>,
    task: Option<Task<()>>,
}
impl EventEmitter<crate::note_permissions::Advice> for TableView {}
impl TableView {
    pub(super) fn render_note_status(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let note = self.notebook.as_ref()?;
        if note.compact {
            return None;
        }
        let hint = t(
            cx,
            if note.page_only {
                "notes.multi.session_result"
            } else if note.stale {
                "notes.results_stale"
            } else if self.target.writable {
                "notes.result_editable"
            } else {
                "notes.result_readonly"
            },
        );
        let status = if note.stale || note.page_only {
            hint.clone()
        } else {
            crate::locale::tr(
                cx,
                "notes.results.complete",
                &[
                    ("count", "1"),
                    ("elapsed", &crate::duration::elapsed(self.elapsed_ms)),
                ],
            )
        };
        Some(
            div()
                .v_flex()
                .gap_1()
                .min_w_0()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .text_sm()
                        .child(gpui_component::Icon::new(if note.stale {
                            IconName::Info
                        } else {
                            IconName::Check
                        }))
                        .child(div().flex_1().min_w_0().truncate().child(status))
                        .child(
                            Button::new("note-single-result-info")
                                .ghost()
                                .small()
                                .icon(
                                    gpui_component::Icon::default()
                                        .path("icons/ai-permissions.svg"),
                                )
                                .tooltip(hint),
                        )
                        .child(
                            Button::new("note-single-result-details")
                                .ghost()
                                .small()
                                .icon(if note.show_details {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .label(t(cx, "notes.results.details"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(note) = &mut this.notebook {
                                        note.show_details = !note.show_details;
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .when(note.show_details, |body| {
                    body.child(
                        div()
                            .id("note-single-frozen-sql")
                            .max_h(px(80.))
                            .overflow_y_scroll()
                            .text_xs()
                            .child(note.plan.sql.clone()),
                    )
                })
                .into_any_element(),
        )
    }
    pub(crate) fn set_note_access_mode(
        &mut self,
        mode: turbodbn_services::access_mode::AccessMode,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = &mut self.notebook else {
            return;
        };
        note.access_mode = mode;
        self.target.writable = mode != turbodbn_services::access_mode::AccessMode::ReadOnly
            && note.source.editable
            && note.saved.profile.supports_grid_mutation()
            && !(note.saved.profile.kind == turbodbn_services::DatabaseKind::MySql
                && !note.saved.profile.mysql_raw_gbk
                && turbodbn_services::mysql::uses_legacy(&note.saved.profile));
        cx.notify();
    }
    pub(crate) fn from_note(
        source: WeakEntity<DatabaseView>,
        binding: (SavedConnection, String),
        execution: (Plan, bool, ResultPage),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (saved, database) = binding;
        let (plan, confirmed, result) = execution;
        let meta = result.grid.unwrap_or(GridSource {
            redis: None,
            object: None,
            schema: Schema::default(),
            editable: false,
            complete_row: false,
        });
        let object = meta.object.clone().unwrap_or(workbench::Object {
            schema: String::new(),
            name: "SQL".into(),
            kind: "query".into(),
            comment: String::new(),
            parent: String::new(),
        });
        let target = OpenTable {
            connection: saved.profile.id,
            database,
            object,
            mode: Mode::Grid,
            generation: saved.generation,
            kind: saved.profile.kind,
            writable: false,
            mysql_raw_gbk: saved.profile.mysql_raw_gbk,
        };
        let mut this = Self::create(
            format!("note-result-{}", Uuid::new_v4()),
            source,
            target,
            false,
            window,
            cx,
        );
        this.options.page_size = 20;
        this.elapsed_ms = result.elapsed_ms;
        this.notebook = Some(NotebookContext {
            saved,
            access_mode: Default::default(),
            plan: plan.clone(),
            confirmed,
            source: meta.clone(),
            redis_pages: Default::default(),
            stale: false,
            page_only: false,
            compact: false,
            show_details: false,
            ticket: None,
            started: std::time::Instant::now(),
            session: None,
            task: None,
        });
        if let Some(redis) = meta.redis.clone() {
            let text = serde_json::to_string_pretty(&result.rows).ok();
            this.schema = Some(meta.schema);
            this.notebook.as_mut().unwrap().compact = true;
            this.receive(
                Ok(Reply::RedisValue(
                    turbodbn_services::database::redis_value::ValuePage {
                        rows: result.rows,
                        kind: redis.kind,
                        ttl: redis.ttl,
                        cursor: redis.cursor,
                        offset: result.offset,
                        text,
                        truncated: false,
                    },
                )),
                cx,
            );
            return this;
        }
        this.receive(
            Ok(Reply::GridPage {
                rows: result.rows,
                schema: meta.schema,
                offset: result.offset,
                more: result.more,
                sql: plan.sql,
                next: None,
                elapsed_ms: result.elapsed_ms,
                keyset: false,
            }),
            cx,
        );
        this
    }
    pub(crate) fn result_pending(&self) -> bool {
        !self.changes.is_empty()
    }
    pub(crate) fn result_busy(&self) -> bool {
        self.busy
    }
    pub(super) fn query_controls(&self) -> bool {
        if matches!(
            self.target.kind,
            turbodbn_services::DatabaseKind::Redis | turbodbn_services::DatabaseKind::External
        ) {
            return false;
        }
        self.notebook
            .as_ref()
            .is_none_or(|note| !note.stale && note.source.object.is_some())
    }
    pub(crate) fn compact_note_result(&mut self) {
        if let Some(note) = &mut self.notebook {
            note.compact = true;
        }
    }
    pub(crate) fn freeze_note_page(&mut self, cx: &mut Context<Self>) {
        if let Some(note) = &mut self.notebook {
            note.page_only = true;
            note.stale = true;
        }
        self.sync_grid(cx);
    }
    pub(crate) fn stale_result(&mut self, cx: &mut Context<Self>) {
        let Some(note) = &mut self.notebook else {
            return;
        };
        if note.stale {
            return;
        }
        note.stale = true;
        self.redis_clock = None;
        self.sync_grid(cx);
    }
    pub(crate) fn cancel_result(&mut self, discard: bool, cx: &mut Context<Self>) {
        let id = self.notebook.as_ref().and_then(|n| n.ticket);
        if let Some(id) = id {
            self.note_log(id, crate::operation_log::Phase::Cancelled, None, cx);
            self.notice = t(cx, "notes.stopped").to_string();
            if self.committing {
                if self.target.kind == turbodbn_services::DatabaseKind::Redis {
                    self.notice = t(cx, "redis.note.write_unknown").to_string();
                    crate::feedback::redis_failure(
                        "redis.note.write_unknown",
                        Some(id),
                        self.notebook
                            .as_ref()
                            .map(|n| n.started.elapsed().as_millis() as u64)
                            .unwrap_or(0),
                        cx,
                    );
                    if let Some(note) = &mut self.notebook {
                        note.stale = true;
                    }
                } else {
                    crate::feedback::error(self.notice.clone(), cx);
                }
            }
        }
        if let Some(note) = &mut self.notebook {
            note.ticket = None;
            note.session = None;
            note.task = None;
        }
        self.busy = false;
        self.counting = false;
        self.committing = false;
        if discard {
            self.changes.clear();
            self.insert_count = 0;
        }
        self.sync_grid(cx);
    }
    fn note_log(
        &self,
        id: Uuid,
        phase: crate::operation_log::Phase,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(output) = self
            .source
            .upgrade()
            .and_then(|db| db.read(cx).output.clone())
        else {
            return;
        };
        let mut record =
            crate::operation_log::Record::new(id, crate::operation_log::Kind::Query, phase);
        record.source = Some(self.target.connection);
        record.command = self.committing;
        record.elapsed_ms = self
            .notebook
            .as_ref()
            .map_or(0, |n| n.started.elapsed().as_millis() as u64);
        if let Some(error) = error {
            record.failure = crate::operation_log::failure_class(error);
        }
        output.update(cx, |output, cx| output.operation(record, cx));
    }
    pub(super) fn note_request(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(note) = &self.notebook else {
            return;
        };
        if note.stale
            || !self
                .source
                .upgrade()
                .is_some_and(|db| db.read(cx).connection_snapshot_current(&note.saved))
        {
            self.receive(
                Err(t(
                    cx,
                    if self.target.kind == turbodbn_services::DatabaseKind::Redis {
                        "redis.note.result_stale"
                    } else {
                        "notes.results_stale"
                    },
                )
                .to_string()),
                cx,
            );
            return;
        }
        let mut commands = vec![];
        if let Some(key) = turbodbn_services::database::notebook_query::command_required(
            note.saved.profile.kind,
            &note.plan.sql,
        ) {
            commands.push(key);
        }
        match &action {
            Action::Commit { changes, .. } => {
                for change in changes {
                    commands.push(if change.original.is_none() {
                        "insert"
                    } else if change.values.is_none() {
                        "delete"
                    } else {
                        "update"
                    });
                }
            }
            Action::RedisWrite(change) => commands.push(change.command()),
            Action::RedisExpiry { .. } => commands.push("update"),
            Action::Count { .. } => commands.push("select"),
            _ => {}
        }
        if let Some(advice) = commands.into_iter().find_map(|key| {
            crate::note_permissions::Advice::for_command(
                note.access_mode,
                &note.saved.profile,
                key,
                cx,
            )
        }) {
            self.receive(Err(advice.message(cx).to_string()), cx);
            cx.emit(advice);
            return;
        }
        let policy = &cx.global::<crate::preferences::Preferences>().database;
        let query_allowed = turbodbn_services::database::notebook_query::command_required(
            note.saved.profile.kind,
            &note.plan.sql,
        )
        .is_some_and(|key| {
            note.access_mode
                .allows_note_effective(key, policy.command_enabled(key))
        });
        if matches!(&action, Action::Count { .. }) && !policy.command_enabled("select") {
            self.receive(Err(t(cx, "settings.sql_policy_blocked").to_string()), cx);
            return;
        }
        let writes_allowed = match &action {
            Action::RedisWrite(change) => note
                .access_mode
                .allows_note_effective(change.command(), policy.command_enabled(change.command())),
            Action::RedisExpiry { .. } => note
                .access_mode
                .allows_note_effective("update", policy.command_enabled("update")),
            Action::Commit { changes, .. } => changes.iter().all(|change| {
                let key = if change.original.is_none() {
                    "insert"
                } else if change.values.is_none() {
                    "delete"
                } else {
                    "update"
                };
                note.access_mode
                    .allows_note_effective(key, policy.command_enabled(key))
            }),
            _ => true,
        };
        if !query_allowed || !writes_allowed {
            self.receive(Err(t(cx, "settings.sql_policy_blocked").to_string()), cx);
            return;
        }
        let saved = note.saved.clone();
        let redis_write = matches!(&action, Action::RedisWrite(_) | Action::RedisExpiry { .. });
        let (request, counting) = if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            let Some(meta) = note.source.redis.as_ref() else {
                self.receive(Err("redis.note.invalid".into()), cx);
                return;
            };
            let action = match action {
                Action::RedisValue {
                    cursor: _,
                    offset,
                    size,
                    ..
                } => {
                    let mut plan = note.plan.clone();
                    if offset > 0
                        && turbodbn_services::database::redis_value::read_command(&plan.sql)
                            .is_ok_and(|a| a[0].ends_with("SCAN"))
                    {
                        let Some(sql) = note.redis_pages.get(&offset) else {
                            self.receive(Err("redis.note.invalid".into()), cx);
                            return;
                        };
                        plan.sql = sql.clone();
                    }
                    Action::NoteExecute {
                        plan,
                        confirmed: false,
                        offset,
                        page_size: size,
                    }
                }
                Action::RedisWrite(mut change) if change.key == meta.key => {
                    if change.delete {
                        if meta.fingerprint.is_none() {
                            self.receive(Err("redis.note.snapshot_required".into()), cx);
                            return;
                        }
                        change.delete_fingerprint = meta.fingerprint.clone();
                    }
                    Action::RedisWrite(change)
                }
                Action::RedisExpiry {
                    key,
                    seconds,
                    confirmed,
                    ..
                } if key == meta.key && confirmed && meta.deadline >= -1 => Action::RedisExpiry {
                    key,
                    seconds,
                    confirmed,
                    expected_deadline: Some(meta.deadline),
                    expected_kind: Some(meta.kind.clone()),
                },
                _ => {
                    self.receive(Err("redis.note.invalid".into()), cx);
                    return;
                }
            };
            (
                Request {
                    database: self.target.database.clone(),
                    action,
                },
                false,
            )
        } else {
            let columns = self.rows.columns.clone();
            let (action, confirmed, counting) = match action {
                Action::GridPage { options, .. } => {
                    (GridAction::Page { options, columns }, note.confirmed, false)
                }
                Action::Count { filter, .. } => {
                    (GridAction::Count { filter, columns }, note.confirmed, true)
                }
                Action::Commit { ddl, changes, .. } if self.target.writable => (
                    GridAction::Commit {
                        ddl,
                        columns,
                        changes,
                    },
                    true,
                    false,
                ),
                _ => {
                    self.receive(Err(t(cx, "grid.readonly").to_string()), cx);
                    return;
                }
            };
            let request = Request {
                database: self.target.database.clone(),
                action: Action::NoteGrid {
                    plan: note.plan.clone(),
                    confirmed,
                    action,
                },
            };
            (request, counting)
        };
        let id = Uuid::new_v4();
        let note = self.notebook.as_mut().unwrap();
        note.ticket = Some(id);
        note.started = std::time::Instant::now();
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            self.committing = redis_write;
        }
        self.busy = true;
        self.counting = counting;
        self.note_log(id, crate::operation_log::Phase::Started, None, cx);
        let database = self.target.database.clone();
        let resolve = saved.clone();
        let endpoint = cx
            .background_executor()
            .spawn(async move { resolve.endpoint(database) });
        let deleted = match &request.action {
            Action::RedisWrite(change) if change.delete => Some(change.key.clone()),
            _ => None,
        };
        let refresh_stats =
            deleted.is_some() || matches!(&request.action, Action::RedisExpiry { .. });
        let task = cx.spawn(async move |view, cx| {
            let result = async {
                let endpoint = endpoint.await?;
                let (session, events) = Session::start(endpoint.profile, endpoint.password, false);
                view.update(cx, |this, _| {
                    if let Some(note) = &mut this.notebook {
                        note.session = Some(session);
                    }
                })
                .map_err(|_| "查询单元已关闭")?;
                while let Ok(event) = events.recv().await {
                    match event {
                        Event::Connected(_) => {
                            view.update(cx, |this, cx| {
                                if !this.source.upgrade().is_some_and(|db| {
                                    db.read(cx).connection_snapshot_current(&saved)
                                }) {
                                    return Err(t(cx, "notes.results_stale").to_string());
                                }
                                if this.target.kind == turbodbn_services::DatabaseKind::Redis {
                                    let required = match &request.action {
                                        Action::RedisWrite(change) => change.command(),
                                        Action::RedisExpiry { .. } => "update",
                                        _ => "select",
                                    };
                                    if !this.redis_note_allowed(required, cx) {
                                        return Err("redis.note.mode_blocked".into());
                                    }
                                }
                                this.notebook
                                    .as_ref()
                                    .and_then(|n| n.session.as_ref())
                                    .ok_or("查询已取消")?
                                    .request(Operation {
                                        id: 1,
                                        kind: OperationKind::Workbench(Box::new(request.clone())),
                                    })
                            })
                            .map_err(|_| "查询单元已关闭")??;
                        }
                        Event::Operation { result, .. } => {
                            return match result {
                                Ok(OperationResult::Workbench(reply)) => Ok(*reply),
                                Ok(_) => Err("查询响应类型无效".into()),
                                Err(error) => Err(error),
                            };
                        }
                        Event::Failed(error) => return Err(error),
                        Event::Disconnected => return Err("查询连接已断开".into()),
                        _ => {}
                    }
                }
                Err("查询连接已关闭".into())
            }
            .await;
            let _ = view.update(cx, |this, cx| {
                if this.notebook.as_ref().and_then(|n| n.ticket) != Some(id) {
                    return;
                }
                this.note_log(
                    id,
                    if result.is_ok() {
                        crate::operation_log::Phase::Succeeded
                    } else {
                        crate::operation_log::Phase::Failed
                    },
                    result.as_ref().err().map(String::as_str),
                    cx,
                );
                if let Some(note) = &mut this.notebook {
                    note.session = None;
                }
                let current = this
                    .source
                    .upgrade()
                    .is_some_and(|db| db.read(cx).connection_snapshot_current(&saved));
                if current && refresh_stats && matches!(&result, Ok(Reply::Executed)) {
                    let source = this.source.clone();
                    let connection = this.target.connection;
                    let generation = this.target.generation;
                    let database = this.target.database.clone();
                    let key = deleted.clone();
                    cx.defer(move |cx| {
                        let _ = source.update(cx, |db, cx| {
                            db.redis_note_applied(
                                connection,
                                generation,
                                &database,
                                key.as_deref(),
                                cx,
                            )
                        });
                    });
                }
                if this.committing
                    && result.is_err()
                    && this.target.kind == turbodbn_services::DatabaseKind::Redis
                {
                    if let Some(note) = &mut this.notebook {
                        note.stale = true;
                    }
                    this.redis_clock = None;
                }
                this.receive(
                    if current {
                        result
                    } else {
                        Err(t(cx, "notes.results_stale").to_string())
                    },
                    cx,
                );
                if let Some(note) = &mut this.notebook {
                    note.ticket = None;
                }
            });
        });
        self.notebook.as_mut().unwrap().task = Some(task);
        cx.notify();
    }
}
