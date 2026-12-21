#[path = "grid_filter.rs"]
mod filter_ui;
#[path = "data_grid.rs"]
mod grid_ui;
#[path = "mongo_workbench.rs"]
mod mongo_ui;
#[path = "note_results.rs"]
mod note_results;
#[path = "redis_editor.rs"]
mod redis_editor;
#[path = "table_cards.rs"]
mod table_cards;
#[path = "grid_value.rs"]
mod value_ui;
#[path = "grid_width.rs"]
mod width_ui;
use crate::{
    database::{DatabaseView, OpenTable},
    locale::t,
};
use gpui::{prelude::*, *};
use gpui_component::table::{Table, TableState};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable, StyledExt, WindowExt,
    button::{Button, ButtonVariants},
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    dock::{Panel, PanelEvent},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    scroll::{Scrollbar, ScrollbarShow},
};
pub(crate) use grid_ui::column_icon;
use std::{collections::BTreeMap, rc::Rc};
use turbodbn_services::database::workbench::{self, Action, Reply, Request, Rows, Schema};
use workbench::{Change, Filter, FilterJoin, FilterSet, PageOptions};
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    Cards,
    Grid,
    Design,
    Indexes,
    StructureCompare,
    Note,
    Er,
    Compare,
    Import,
    Export,
}
pub struct TableDraftChanged;
pub(crate) struct ClearNoteResults;
impl EventEmitter<ClearNoteResults> for TableView {}
impl EventEmitter<TableDraftChanged> for TableView {}
pub struct FilterSqlReady(pub String);
impl EventEmitter<FilterSqlReady> for TableView {}
fn excel_tsv_field(value: &str) -> String {
    if value.contains(['\t', '\r', '\n', '"']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}
#[cfg(test)]
mod excel_copy_tests {
    #[test]
    fn fields_preserve_excel_delimiters_and_unicode() {
        assert_eq!(super::excel_tsv_field("中文"), "中文");
        assert_eq!(super::excel_tsv_field("a\tb\nc\"d"), "\"a\tb\nc\"\"d\"");
        assert_eq!(super::excel_tsv_field(""), "");
    }
}
#[derive(Clone, Default)]
struct CopySelection {
    rows: std::collections::BTreeSet<usize>,
    columns: std::collections::BTreeSet<usize>,
    anchor: Option<(usize, usize)>,
    all: bool,
    rectangle: Option<((usize, usize), (usize, usize))>,
}
pub struct TableView {
    copy_selection: CopySelection,
    rectangle_dragged: bool,
    _lifetime: crate::lifecycle::Guard,
    cards: Vec<workbench::Object>,
    cards_more: bool,
    cards_offset: usize,
    cards_search: Entity<InputState>,
    cards_scroll: UniformListScrollHandle,
    _cards_subscription: Subscription,
    cards_query: String,
    cards_columns: usize,
    cards_visible: std::ops::Range<usize>,
    cards_details: BTreeMap<String, workbench::TableCardDetails>,
    er_card_scrolls: BTreeMap<String, ScrollHandle>,
    er_masonry_scroll: ScrollHandle,
    er_viewport: Size<Pixels>,
    er_positions: Vec<(f32, f32, f32)>,
    er_field_counts: BTreeMap<String, usize>,
    cards_details_failed: std::collections::BTreeSet<String>,
    cards_detail_task: Option<Task<()>>,
    cards_detail_epoch: u64,
    _pane_focus: Subscription,
    compare_subscription: Option<Subscription>,
    restored: bool,
    restore_auto_attempted: bool,
    restore_connection: Option<Subscription>,
    restored_comparison: Option<[OpenTable; 2]>,
    compare_view: Option<Entity<crate::table_compare::Comparison>>,
    filter_only: bool,
    designer: Option<Entity<crate::table_designer::Designer>>,
    indexes: Option<Entity<crate::index_workbench::Indexes>>,
    index_pending: bool,
    mongo_dirty: bool,
    mongo_preview: Option<turbodbn_core::mongo::Mutation>,
    mongo: Option<std::sync::Arc<turbodbn_core::mongo::Projection>>,
    mongo_tree: Option<Entity<crate::mongo_tree::MongoTree>>,
    mongo_subscription: Option<Subscription>,
    mongo_inspect: bool,
    mongo_epoch: u64,
    widths: width_ui::Layout,
    auto_widths: BTreeMap<String, f32>,
    widths_writable: bool,
    width_revision: u64,
    width_sender: Option<async_channel::Sender<width_ui::Layout>>,
    notebook: Option<note_results::NotebookContext>,
    redis_cursor: String,
    redis_kind: String,
    redis_ttl: i64,
    redis_read_at: std::time::Instant,
    redis_truncated: bool,
    redis_clock: Option<Task<()>>,
    redis_toolbar_scroll: ScrollHandle,
    document: Option<Entity<crate::result_document::ResultDocument>>,
    json_mode: bool,
    cell_detail: bool,
    key: String,
    source: WeakEntity<DatabaseView>,
    target: OpenTable,
    focus: FocusHandle,
    rows: Rows,
    schema: Option<Schema>,
    offset: usize,
    more: bool,
    busy: bool,
    counting: bool,
    notice: String,
    sql: String,
    grid_state: Entity<TableState<grid_ui::GridDelegate>>,
    options: PageOptions,
    filter_draft: Option<filter_ui::Draft>,
    last_options: PageOptions,
    anchors: BTreeMap<usize, Option<Vec<String>>>,
    page_size_input: Entity<InputState>,
    page_number_input: Entity<InputState>,
    sync_pager_inputs: bool,
    _pager_subscriptions: Vec<Subscription>,
    er_scroll: ScrollHandle,
    elapsed_ms: u64,
    total: Option<u64>,
    keyset: bool,
    selected: Option<(usize, usize)>,
    highlight: bool,
    highlight_color: Option<Hsla>,
    color_picker: Entity<ColorPickerState>,
    _color_subscription: Subscription,
    changes: BTreeMap<usize, Change>,
    insert_count: usize,
    committing: bool,
}
impl TableView {
    pub(crate) fn page_search_matches(&self, query: &str) -> Vec<(usize, usize)> {
        if query.is_empty() {
            return Vec::new();
        }
        let data = self.display_rows();
        let headers = data.columns.iter().enumerate().filter_map(|(c, name)| {
            name.to_lowercase()
                .contains(query)
                .then_some((usize::MAX, c))
        });
        headers
            .chain(data.values.iter().enumerate().flat_map(|(r, row)| {
                row.iter().enumerate().filter_map(move |(c, v)| {
                    v.as_ref()
                        .filter(|v| v.to_lowercase().contains(query))
                        .map(|_| (r, c))
                })
            }))
            .take(10000)
            .collect()
    }
    pub(crate) fn page_search_reveal(
        &mut self,
        row: usize,
        col: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if row == usize::MAX {
            self.copy_selection = CopySelection {
                columns: [col].into_iter().collect(),
                ..Default::default()
            };
            self.focus.focus(window);
            self.sync_grid(cx);
        } else {
            self.select_cell(row, col, window, cx);
        }
        self.grid_state.update(cx, |table, cx| {
            if row != usize::MAX {
                table.scroll_to_row(row, cx);
            }
            table.scroll_to_col(col + 1, cx);
        });
        cx.notify();
    }
}
impl TableView {
    pub(crate) fn release_display_caches(&mut self, cx: &mut Context<Self>) {
        self.grid_state
            .update(cx, |table, _| table.delegate_mut().release_display_caches());
    }

    pub(crate) fn note_scroll_handles(&self, cx: &App) -> Vec<ScrollHandle> {
        let grid = self.grid_state.read(cx);
        let mut handles = vec![
            grid.vertical_scroll_handle.0.borrow().base_handle.clone(),
            grid.horizontal_scroll_handle.base_handle().clone(),
        ];
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            handles.push(self.redis_toolbar_scroll.clone());
        }
        if let Some(document) = &self.document {
            handles.extend(document.read(cx).note_scroll_handles());
        }
        handles
    }
    pub(crate) fn restoration(&self, cx: &App) -> (OpenTable, Option<[OpenTable; 2]>) {
        let mut target = self.target.clone();
        if target.mode == Mode::Indexes && target.object.kind.starts_with("index-") {
            target.object.kind = "index".into();
        }
        (
            target,
            self.compare_view
                .as_ref()
                .map(|view| view.read(cx).snapshot(cx))
                .or_else(|| self.restored_comparison.clone()),
        )
    }
    pub(crate) fn route_index_request(
        &mut self,
        target: &OpenTable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.mode == Mode::Indexes
            && let Some(indexes) = &self.indexes
        {
            indexes.update(cx, |indexes, cx| {
                indexes.request(
                    &target.object.kind,
                    &target.object.name,
                    &target.object.parent,
                    window,
                    cx,
                )
            });
        }
    }
    pub(crate) fn tab_identity(&self, cx: &App) -> (String, String, String) {
        let profile = self.source.upgrade().and_then(|source| {
            source
                .read(cx)
                .note_profile(self.target.connection)
                .cloned()
        });
        let label = t(
            cx,
            match self.target.mode {
                Mode::Cards => "database.cards.title",
                Mode::Grid => "dbwork.data",
                Mode::Design => "designer.title",
                Mode::Indexes => "indexes.title",
                Mode::StructureCompare => "compare.structure",
                Mode::Note => "dbwork.note",
                Mode::Er => "dbwork.er",
                Mode::Compare => "dbwork.compare",
                Mode::Import => "dbwork.import",
                Mode::Export => "dbwork.export",
            },
        );
        (
            format!(
                "{} · {}",
                if self.target.object.name.is_empty() {
                    &self.target.database
                } else {
                    &self.target.object.name
                },
                label
            ),
            profile
                .as_ref()
                .map(|p| p.group.clone())
                .unwrap_or_default(),
            profile
                .map(|p| {
                    format!(
                        "{} · {}:{} · {}",
                        p.name, p.host, p.port, self.target.database
                    )
                })
                .unwrap_or_default(),
        )
    }
    pub(crate) fn matches_target(&self, target: &OpenTable) -> bool {
        self.target.connection == target.connection
            && self.target.database == target.database
            && self.target.object.schema == target.object.schema
            && self.target.object.name == target.object.name
            && self.target.mode == target.mode
            && (target.mode != Mode::Indexes || self.target.object.parent == target.object.parent)
            && (self.restored || self.target.generation == target.generation)
    }
    pub(crate) fn restored(
        key: String,
        source: WeakEntity<DatabaseView>,
        target: OpenTable,
        comparison: Option<[OpenTable; 2]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::create(key, source, target, false, window, cx);
        this.restored = true;
        this.restored_comparison = comparison;
        this
    }
    pub(crate) fn resume_restored(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.restored {
            return;
        }
        let Some(source) = self.source.upgrade() else {
            return;
        };
        let database = source.read(cx);
        let Some(profile) = database.note_profile(self.target.connection).cloned() else {
            crate::feedback::error(t(cx, "tabs.restore_missing"), cx);
            return;
        };
        if database.note_connection_state(profile.id) != Some(true) {
            if self.restore_connection.is_some() {
                return;
            }
            let id = profile.id;
            let mut started = database.note_connection_state(id).is_none();
            self.restore_connection = Some(cx.observe_in(
                &source,
                window,
                move |this, source, window, cx| {
                    let state = source.read(cx).note_connection_state(id);
                    started |= state.is_none();
                    if state == Some(true) {
                        this.restore_connection = None;
                        cx.defer_in(window, |this, window, cx| this.resume_restored(window, cx));
                    } else if state == Some(false) && started {
                        this.restore_connection = None;
                    }
                    cx.notify();
                },
            ));
            cx.defer_in(window, move |this, window, cx| {
                source.update(cx, |database, cx| database.connect_saved(id, window, cx));
                if source.read(cx).note_connection_state(id) == Some(false) {
                    this.restore_connection = None;
                    cx.notify();
                }
            });
            cx.notify();
            return;
        }
        if profile.kind != self.target.kind
            || profile.kind == turbodbn_services::DatabaseKind::PostgreSql
                && profile.database != self.target.database
        {
            crate::feedback::error(t(cx, "tabs.restore_changed"), cx);
            return;
        }
        self.restore_connection = None;
        self.target.generation = database.note_generation(profile.id);
        self.target.writable = profile.supports_grid_mutation();
        self.target.mysql_raw_gbk = profile.mysql_raw_gbk;
        self.restored = false;
        if matches!(self.target.mode, Mode::Compare | Mode::StructureCompare) {
            let source = self.source.clone();
            let target = self.target.clone();
            let restored = self.restored_comparison.take();
            self.compare_view = Some(cx.new(|cx| {
                let mut view = crate::table_compare::Comparison::new(source, target, window, cx);
                if let Some(targets) = restored {
                    view.restore_sources(targets, window, cx);
                }
                view
            }));
        } else if !matches!(self.target.mode, Mode::Design | Mode::Indexes) {
            self.load(cx);
        }
        cx.notify();
    }
    pub(crate) fn can_detach(&self) -> bool {
        matches!(self.target.mode, Mode::Grid | Mode::Cards | Mode::Er)
            && matches!(
                self.target.kind,
                turbodbn_services::DatabaseKind::MySql
                    | turbodbn_services::DatabaseKind::PostgreSql
                    | turbodbn_services::DatabaseKind::Sqlite
                    | turbodbn_services::DatabaseKind::ClickHouse
                    | turbodbn_services::DatabaseKind::Redis
            )
            && !self.filter_only
            && self.mongo.is_none()
    }
    pub(crate) fn transfer_busy(&self) -> bool {
        self.busy || self.committing || self.restore_connection.is_some()
    }
    pub(crate) fn staged(&self) -> bool {
        self.index_pending || !self.changes.is_empty()
    }
    pub(crate) fn writing(&self) -> bool {
        self.committing
    }
    pub(crate) fn discard_staged(&mut self, cx: &mut Context<Self>) {
        if !self.committing {
            if let Some(indexes) = &self.indexes {
                indexes.update(cx, |indexes, cx| indexes.discard(cx));
            }
            self.index_pending = false;
            self.changes.clear();
            self.insert_count = 0;
            self.selected = None;
            self.sync_grid(cx);
        }
    }

    pub fn filter_builder(
        source: WeakEntity<DatabaseView>,
        target: OpenTable,
        schema: Schema,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::create("query-filter".into(), source, target, false, window, cx);
        view.filter_only = true;
        view.rows.columns = schema.columns.iter().map(|c| c.name.clone()).collect();
        view.schema = Some(schema);
        view
    }

    pub(crate) fn mongo_unsaved(&self) -> bool {
        self.mongo_dirty || (self.mongo.is_some() && self.committing)
    }
    pub(crate) fn discard_mongo(&mut self, cx: &mut Context<Self>) {
        if self.committing {
            return;
        }
        self.mongo_dirty = false;
        self.mongo_preview = None;
        if let Some(tree) = &self.mongo_tree {
            tree.update(cx, |tree, cx| tree.finish(true, cx));
        }
    }
    pub(crate) fn update_blocked(&self) -> bool {
        !self.changes.is_empty()
            || self.committing
            || self.busy
            || self.counting
            || self.mongo_pending()
    }
    pub fn new(
        key: String,
        source: WeakEntity<DatabaseView>,
        target: OpenTable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::create(key, source, target, true, window, cx)
    }
    fn create(
        key: String,
        source: WeakEntity<DatabaseView>,
        target: OpenTable,
        autoload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.defer_in(window, |this, _, cx| this.init_widths(cx));
        if autoload {
            cx.defer_in(window, |this, _, cx| {
                if !matches!(
                    this.target.mode,
                    Mode::Design | Mode::Indexes | Mode::Compare | Mode::StructureCompare
                ) {
                    this.load(cx);
                }
            });
        }
        let page_size = cx
            .global::<crate::preferences::Preferences>()
            .database
            .page_size
            .clamp(1, 1000);
        let page_size_input =
            cx.new(|cx| InputState::new(window, cx).default_value(page_size.to_string()));
        let page_number_input = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let pager_subscriptions = [
            (page_size_input.clone(), true),
            (page_number_input.clone(), false),
        ]
        .into_iter()
        .map(|(input, size)| {
            cx.subscribe_in(
                &input,
                window,
                move |_, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        cx.defer_in(window, move |this, _, cx| this.apply_pager_input(size, cx));
                    }
                },
            )
        })
        .collect();
        let grid_state = cx.new(|cx| {
            TableState::new(grid_ui::GridDelegate::new(), window, cx)
                .row_selectable(false)
                .col_selectable(false)
                .col_movable(false)
                .col_resizable(false)
        });
        let highlight_color = default_highlight_color(cx);
        let color_picker =
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(highlight_color));
        let color_subscription =
            cx.subscribe(&color_picker, |this, _, event: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(color) = event;
                this.highlight_color = *color;
                this.highlight = true;
                this.sync_selection(cx);
            });
        let focus = cx.focus_handle();
        let pane_focus = cx.on_focus_in(&focus, window, |this, _, cx| {
            crate::tabs::layout(crate::tabs::LayoutAction::Activate(this.key.clone()), cx)
        });
        let cards_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "database.cards.search")));
        let cards_subscription = cx.subscribe(&cards_search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.cards_mode() {
                this.reset_card_details();
                this.cards.clear();
                this.cards_offset = 0;
                this.cards_more = false;
                this.er_positions.clear();
                this.er_masonry_scroll.set_offset(point(px(0.), px(0.)));
                this.load(cx);
            }
        });
        Self {
            copy_selection: Default::default(),
            rectangle_dragged: false,
            cards: vec![],
            cards_more: false,
            cards_offset: 0,
            cards_search,
            cards_scroll: UniformListScrollHandle::new(),
            _cards_subscription: cards_subscription,
            cards_query: String::new(),
            cards_columns: 2,
            cards_visible: 0..0,
            cards_details: BTreeMap::new(),
            er_card_scrolls: BTreeMap::new(),
            er_masonry_scroll: ScrollHandle::new(),
            er_viewport: size(px(900.), px(700.)),
            er_positions: vec![],
            er_field_counts: BTreeMap::new(),
            cards_details_failed: Default::default(),
            cards_detail_task: None,
            cards_detail_epoch: 0,
            _lifetime: crate::lifecycle::Guard::new(crate::lifecycle::Kind::TableView),
            compare_subscription: None,
            restored: false,
            restore_auto_attempted: false,
            restore_connection: None,
            restored_comparison: None,
            compare_view: None,
            filter_only: false,
            designer: None,
            indexes: None,
            index_pending: false,
            mongo_dirty: false,
            mongo_preview: None,
            mongo: None,
            mongo_tree: None,
            mongo_subscription: None,
            mongo_inspect: false,
            mongo_epoch: 0,
            widths: Default::default(),
            auto_widths: BTreeMap::new(),
            widths_writable: true,
            width_revision: 0,
            width_sender: None,
            notebook: None,
            redis_cursor: "0".into(),
            redis_kind: String::new(),
            redis_ttl: -2,
            redis_read_at: std::time::Instant::now(),
            redis_truncated: false,
            redis_clock: None,
            redis_toolbar_scroll: ScrollHandle::new(),
            document: None,
            json_mode: false,
            cell_detail: false,
            grid_state,
            options: PageOptions {
                page_size,
                ..PageOptions::default()
            },
            filter_draft: None,
            last_options: PageOptions::default(),
            anchors: BTreeMap::new(),
            page_size_input,
            page_number_input,
            sync_pager_inputs: false,
            _pager_subscriptions: pager_subscriptions,
            er_scroll: ScrollHandle::new(),
            elapsed_ms: 0,
            total: None,
            keyset: false,
            selected: None,
            highlight: true,
            highlight_color: None,
            color_picker,
            _color_subscription: color_subscription,
            changes: BTreeMap::new(),
            insert_count: 0,
            committing: false,
            key,
            source,
            target,
            focus,
            _pane_focus: pane_focus,
            rows: Rows::default(),
            schema: None,
            offset: 0,
            more: false,
            busy: false,
            counting: false,
            notice: String::new(),
            sql: String::new(),
        }
    }
    fn request(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.notebook.is_some() {
            self.note_request(action, cx);
            return;
        }
        if self.busy {
            return;
        }
        let paging = matches!(&action, Action::GridPage { .. });
        let counting = matches!(&action, Action::Count { .. });
        let target = cx.entity().downgrade();
        let request = Request {
            database: self.target.database.clone(),
            action,
        };
        match self.source.update(cx, |source, cx| {
            source.table_request(
                self.target.connection,
                self.target.generation,
                request,
                target,
                cx,
            )
        }) {
            Ok(Ok(())) => {
                self.busy = true;
                self.counting = counting;
                self.notice = if self.target.mode == Mode::Grid {
                    String::new()
                } else {
                    t(cx, "dbwork.loading").to_string()
                };
            }
            Ok(Err(e)) => self.notice = crate::locale::message(cx, &e).to_string(),
            Err(_) => self.notice = t(cx, "dbwork.disconnected").to_string(),
        }
        if !self.busy {
            if paging {
                self.sync_pager_inputs = true;
                self.options = self.last_options.clone();
                self.offset = self.options.offset;
            }
            crate::feedback::error(self.notice.clone(), cx);
        }
        cx.notify();
    }
    fn database_er(&self) -> bool {
        self.target.mode == Mode::Er && self.target.object.name.is_empty()
    }
    fn cards_mode(&self) -> bool {
        self.target.mode == Mode::Cards || self.database_er()
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.cards_mode() {
            if self.busy {
                return;
            }
            self.cards_query = self.cards_search.read(cx).value().to_string();
            self.request(
                Action::BrowseCatalog {
                    category: "relations".into(),
                    search: self.cards_search.read(cx).value().to_string(),
                    offset: self.cards_offset,
                    limit: 200,
                    include_comments: self.database_er(),
                },
                cx,
            );
            return;
        }

        if self.mongo_pending() {
            crate::feedback::error(t(cx, "mongo.document.pending"), cx);
            return;
        }
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            self.request(
                Action::RedisValue {
                    key: self
                        .target
                        .object
                        .parent
                        .as_bytes()
                        .chunks(2)
                        .filter_map(|c| {
                            std::str::from_utf8(c)
                                .ok()
                                .and_then(|s| u8::from_str_radix(s, 16).ok())
                        })
                        .collect(),
                    cursor: self.redis_cursor.clone(),
                    offset: self.offset,
                    size: if self.notebook.is_some() {
                        self.options.page_size
                    } else {
                        100
                    },
                },
                cx,
            );
            return;
        }
        if matches!(self.target.mode, Mode::Er | Mode::Import) {
            self.request(Action::Describe(self.target.object.clone()), cx);
        } else {
            if !self.changes.is_empty() {
                crate::feedback::error(t(cx, "grid.pending"), cx);
                return;
            }
            self.options.offset = self.offset;
            self.request(
                Action::GridPage {
                    object: self.target.object.clone(),
                    options: self.options.clone(),
                },
                cx,
            );
        }
    }

    pub fn receive(&mut self, result: Result<Reply, String>, cx: &mut Context<Self>) {
        self.busy = false;
        self.counting = false;
        match result {
            Ok(Reply::CatalogPage { objects, more }) if self.cards_mode() => {
                if self.cards_query != self.cards_search.read(cx).value().as_ref() {
                    self.cards.clear();
                    self.cards_offset = 0;
                    self.load(cx);
                    return;
                }
                self.notice.clear();
                self.cards_offset += objects.len();
                self.cards
                    .extend(objects.into_iter().filter(|object| object.kind == "table"));
                self.cards.truncate(20_000);
                if self.cards.len() >= 20_000 && more {
                    self.notice = t(cx, "database.cards.limit").to_string();
                }
                self.cards_more = more && self.cards.len() < 20_000;
                cx.notify();
                return;
            }
            Ok(Reply::MongoPage(page)) => {
                self.receive_mongo(page, cx);
                return;
            }
            Ok(Reply::MongoWritten { inserted }) => {
                self.mongo_dirty = false;
                self.total = None;
                if let Some(tree) = &self.mongo_tree {
                    tree.update(cx, |tree, cx| tree.finish(true, cx));
                }
                self.committing = false;
                crate::feedback::success(
                    t(
                        cx,
                        if inserted {
                            "mongo.document.inserted"
                        } else {
                            "mongo.document.updated"
                        },
                    ),
                    cx,
                );
                let view = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| this.load(cx));
                });
                return;
            }
            Ok(Reply::NoteResult(result))
                if self.target.kind == turbodbn_services::DatabaseKind::Redis =>
            {
                let Some(meta) = result.grid.and_then(|g| g.redis) else {
                    self.receive(Err("redis.note.invalid".into()), cx);
                    return;
                };
                if let Some(note) = &mut self.notebook {
                    note.source.editable = meta.editable;
                    note.source.redis = Some(meta.clone());
                }
                self.elapsed_ms = result.elapsed_ms;
                let text = serde_json::to_string_pretty(&result.rows).ok();
                self.receive(
                    Ok(Reply::RedisValue(
                        turbodbn_services::database::redis_value::ValuePage {
                            rows: result.rows,
                            kind: meta.kind,
                            ttl: meta.ttl,
                            cursor: meta.cursor,
                            offset: result.offset,
                            text,
                            truncated: false,
                        },
                    )),
                    cx,
                );
                return;
            }
            Ok(Reply::RedisValue(page)) => {
                if let Some(note) = &mut self.notebook {
                    note.redis_pages
                        .entry(page.offset)
                        .or_insert_with(|| note.plan.sql.clone());
                    if let Some(cursor) = &page.cursor {
                        if note.redis_pages.len() < 256 {
                            let mut sql = note.plan.sql.clone();
                            if let Ok(mut args) =
                                turbodbn_services::database::redis_value::read_command(&sql)
                                && args[0].ends_with("SCAN")
                            {
                                args[2] = cursor.clone();
                                sql = args
                                    .iter()
                                    .map(|a| serde_json::to_string(a).unwrap_or_default())
                                    .collect::<Vec<_>>()
                                    .join(" ");
                            }
                            note.redis_pages
                                .insert(page.offset + page.rows.values.len().max(1), sql);
                        } else {
                            crate::feedback::error(t(cx, "redis.note.page_limit"), cx);
                        }
                    }
                }
                self.redis_kind = page.kind.clone();
                self.redis_ttl = page.ttl;
                self.redis_read_at = std::time::Instant::now();
                self.redis_truncated = page.truncated;
                self.redis_clock = if page.ttl > 0 {
                    Some(cx.spawn(async move |view, cx| {
                        loop {
                            gpui::Timer::after(std::time::Duration::from_secs(1)).await;
                            let Ok(active) = view.update(cx, |this, cx| {
                                cx.notify();
                                this.redis_read_at.elapsed().as_secs()
                                    < this.redis_ttl.max(0) as u64
                            }) else {
                                break;
                            };
                            if !active {
                                break;
                            }
                        }
                    }))
                } else {
                    None
                };
                self.copy_selection = Default::default();
                self.rows = page.rows;
                self.offset = page.offset;
                self.more = page.cursor.is_some()
                    && self
                        .notebook
                        .as_ref()
                        .is_none_or(|n| n.redis_pages.len() < 256);
                self.redis_cursor = page.cursor.unwrap_or_else(|| "0".into());
                self.sql = page.text.unwrap_or_default();
                self.notice = crate::locale::tr(
                    cx,
                    "redis.value_info",
                    &[
                        ("kind", &page.kind),
                        ("ttl", &page.ttl.to_string()),
                        (
                            "scope",
                            if page.truncated {
                                "64 KiB / 1000"
                            } else {
                                "—"
                            },
                        ),
                    ],
                )
                .to_string();
                self.sync_grid(cx);
            }
            Ok(Reply::GridPage {
                rows,
                schema,
                offset,
                more,
                sql,
                next,
                elapsed_ms,
                keyset,
            }) => {
                self.sync_pager_inputs = true;
                self.last_options = self.options.clone();
                self.copy_selection = Default::default();
                self.rows = rows;
                self.schema = Some(schema);
                self.offset = offset;
                self.more = more;
                self.sql = sql;
                self.anchors.insert(offset, self.options.after.clone());
                if more {
                    self.anchors
                        .insert(offset + self.options.page_size, next.clone());
                }
                self.elapsed_ms = elapsed_ms;
                self.keyset = keyset;
                self.selected = None;
                self.notice = String::new();
                self.sync_grid(cx);
                self.grid_state
                    .update(cx, |table, cx| table.scroll_to_row(0, cx));
            }
            Ok(Reply::Count(count)) => {
                self.total = Some(count);
                self.notice.clear();
            }
            Err(e) => {
                if let Some(tree) = &self.mongo_tree {
                    tree.update(cx, |tree, cx| tree.finish(false, cx));
                }
                self.committing = false;
                self.mongo_epoch += 1;
                self.sync_pager_inputs = true;
                self.options = self.last_options.clone();
                self.offset = self.options.offset;
                self.committing = false;
                if self.target.kind == turbodbn_services::DatabaseKind::Redis {
                    crate::feedback::redis_failure(
                        &e,
                        self.notebook.as_ref().and_then(|n| n.ticket),
                        self.notebook
                            .as_ref()
                            .map(|n| n.started.elapsed().as_millis() as u64)
                            .unwrap_or(0),
                        cx,
                    );
                } else {
                    crate::feedback::error(e.clone(), cx);
                }
                self.notice = crate::locale::message(cx, &e).to_string();
            }
            Ok(Reply::Page {
                rows,
                offset,
                more,
                sql,
            }) => {
                self.copy_selection = Default::default();
                self.rows = rows;
                self.offset = offset;
                self.more = more;
                self.sql = sql;
                self.notice = t(cx, "dbwork.page.notice").to_string();
            }
            Ok(Reply::Schema(schema)) => {
                self.schema = Some(schema);
                self.notice = String::new();
            }
            Ok(Reply::Executed) => {
                self.notice = if self.committing
                    && self.target.kind != turbodbn_services::DatabaseKind::Redis
                {
                    crate::locale::tr(
                        cx,
                        "grid.commit.saved",
                        &[("count", &self.changes.len().to_string())],
                    )
                    .to_string()
                } else if self.target.kind == turbodbn_services::DatabaseKind::Redis {
                    t(cx, "redis.write_applied").to_string()
                } else {
                    t(cx, "dbwork.executed").to_string()
                };
                crate::feedback::success(self.notice.clone(), cx);
                if self.committing || self.target.kind == turbodbn_services::DatabaseKind::Redis {
                    if self.target.kind == turbodbn_services::DatabaseKind::Redis {
                        self.offset = 0;
                        self.redis_cursor = "0".into();
                        if let Some(note) = &mut self.notebook {
                            note.redis_pages.clear();
                        }
                    }
                    self.committing = false;
                    self.changes.clear();
                    self.insert_count = 0;
                    self.total = None;
                    self.selected = None;
                    self.sync_grid(cx);
                    let view = cx.entity().downgrade();
                    cx.defer(move |cx| {
                        let _ = view.update(cx, |this, cx| this.load(cx));
                    });
                }
            }
            _ => self.notice = t(cx, "dbwork.unexpected").to_string(),
        }
        cx.notify();
    }
    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mongo_rows = self.mongo.as_ref().map(|data| Rows {
            columns: self.rows.columns.clone(),
            values: data
                .documents
                .iter()
                .map(|doc| {
                    self.rows
                        .columns
                        .iter()
                        .map(|key| doc.get(key).map(ToString::to_string))
                        .collect()
                })
                .collect(),
        });
        match workbench::export_csv(mongo_rows.as_ref().unwrap_or(&self.rows)) {
            Ok(text) => save_text(text, "data-page.csv", window, cx),
            Err(e) => {
                self.notice = crate::locale::message(cx, &e).to_string();
                cx.notify();
            }
        }
    }
    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(schema) = self.schema.clone() else {
            return;
        };
        let target = self.target.clone();
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(cx, "dbwork.import.csv")),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = pick.await
                && let Some(path) = paths.into_iter().next()
            {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        use std::io::Read;
                        let mut text = String::new();
                        std::fs::File::open(path)
                            .map_err(|e| e.to_string())?
                            .take(48_001)
                            .read_to_string(&mut text)
                            .map_err(|e| e.to_string())?;
                        workbench::import_csv(
                            target.kind,
                            &target.database,
                            &target.object,
                            &schema.columns,
                            &text,
                        )
                    })
                    .await;
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |this, cx| match result {
                        Ok(sql) => this.preview(sql, window, cx),
                        Err(e) => {
                            this.notice = e;
                            cx.notify();
                        }
                    });
                });
            }
        })
        .detach();
    }
    fn preview(&mut self, sql: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let target = format!("{} / {}", self.target.database, self.target.object.name);
        let guard = self
            .schema
            .as_ref()
            .map(|s| (self.target.object.clone(), s.ddl.clone()));
        crate::feedback::sql_preview(sql, target, window, cx, move |sql, _, cx| {
            view.update(cx, |this, cx| {
                this.request(
                    Action::Execute {
                        sql,
                        guard: guard.clone(),
                    },
                    cx,
                );
                this.busy
            })
            .unwrap_or(false)
        });
    }
    fn grid(&self, cx: &Context<Self>) -> AnyElement {
        if self.rows.columns.is_empty() && self.rows.values.is_empty() && self.insert_count == 0 {
            return div()
                .v_flex()
                .size_full()
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .h_flex()
                        .gap_3()
                        .px_2()
                        .py_1()
                        .children(self.rows.columns.iter().take(64).cloned()),
                )
                .child(
                    div()
                        .flex_1()
                        .h_flex()
                        .justify_center()
                        .child(t(cx, "notes.empty_result")),
                )
                .into_any_element();
        }
        let state = self.grid_state.read(cx);
        let vertical = state.vertical_scroll_handle.clone();
        let horizontal = state.horizontal_scroll_handle.clone();
        // Match the component's medium header (32px) and the fixed 58px row-number column.
        // Scrollbar itself suppresses an axis when its content fits the viewport.
        div()
            .relative()
            .size_full()
            .on_drop(width_ui::drop_width)
            .child(Table::new(&self.grid_state).scrollbar_visible(false, false))
            .when(
                !self.rows.values.is_empty() || self.insert_count > 0,
                |grid| {
                    grid.child(
                        div()
                            .absolute()
                            .top(px(32.))
                            .right_0()
                            .bottom_0()
                            .w(px(16.))
                            .child(
                                Scrollbar::vertical(&vertical)
                                    .scrollbar_show(ScrollbarShow::Always),
                            ),
                    )
                },
            )
            .child(
                div()
                    .absolute()
                    .left(px(grid_ui::ROW_NUMBER_WIDTH))
                    .right_0()
                    .bottom_0()
                    .h(px(16.))
                    .child(
                        Scrollbar::horizontal(&horizontal).scrollbar_show(ScrollbarShow::Always),
                    ),
            )
            .into_any_element()
    }
    fn display_rows(&self) -> Rows {
        let mut rows = self.rows.clone();
        rows.values.resize(
            rows.values.len() + self.insert_count,
            vec![None; rows.columns.len()],
        );
        for (row, change) in &self.changes {
            if let Some(values) = &change.values
                && let Some(target) = rows.values.get_mut(*row)
            {
                for (name, value) in values {
                    if let Some(col) = rows.columns.iter().position(|c| c == name) {
                        target[col] = value.clone();
                    }
                }
            }
        }
        rows
    }
    fn show_document(
        &mut self,
        cell: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mongo.is_some() {
            if let Some((row, col)) = cell {
                self.open_mongo_node(row, col, cx);
            }
            self.json_mode = true;
            cx.notify();
            return;
        }
        let mut rows = self.display_rows();
        self.cell_detail = cell.is_some();
        if let Some((r, c)) = cell {
            let Some(value) = rows.values.get(r).and_then(|row| row.get(c)).cloned() else {
                return;
            };
            rows = Rows {
                columns: vec![rows.columns[c].clone()],
                values: vec![vec![value]],
            };
        }
        self.json_mode = true;
        self.document =
            Some(cx.new(|cx| crate::result_document::ResultDocument::new(rows, window, cx)));
        cx.notify();
    }
    fn document_controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        crate::result_document::switches(self.json_mode, self.busy, cx, move |json, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                if json {
                    this.show_document(None, window, cx);
                } else {
                    this.json_mode = false;
                    this.cell_detail = false;
                    this.document = None;
                    cx.notify();
                }
            });
        })
    }
    fn result_content(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(tree) = &self.mongo_tree {
            if self.json_mode {
                return tree.clone().into_any_element();
            }
            if self.mongo_inspect {
                return div()
                    .v_flex()
                    .size_full()
                    .min_h_0()
                    .child(div().flex_1().min_h_0().child(self.grid(cx)))
                    .child(
                        div()
                            .h(px(300.))
                            .min_h(px(120.))
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .v_flex()
                            .min_h_0()
                            .child(
                                Button::new("mongo-inspector-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .tooltip(t(cx, "mongo.node.hide"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.mongo_inspect = false;
                                        cx.notify();
                                    })),
                            )
                            .child(div().flex_1().min_h_0().child(tree.clone())),
                    )
                    .into_any_element();
            }
        }
        if self.json_mode
            && let Some(document) = &self.document
        {
            if self.cell_detail {
                use gpui_component::resizable::{h_resizable, resizable_panel};
                let owner = cx.entity().downgrade();
                h_resizable(("cell-detail", cx.entity_id()))
                    .child(
                        resizable_panel()
                            .child(div().size_full().min_w_0().min_h_0().child(self.grid(cx))),
                    )
                    .child(
                        resizable_panel().child(
                            div()
                                .size_full()
                                .v_flex()
                                .min_w_0()
                                .min_h_0()
                                .border_l_1()
                                .border_color(cx.theme().border)
                                .child(
                                    div()
                                        .h_flex()
                                        .justify_between()
                                        .px_2()
                                        .py_1()
                                        .child(t(cx, "result.full_value"))
                                        .child(
                                            Button::new("close-cell-detail")
                                                .ghost()
                                                .icon(IconName::ArrowLeft)
                                                .label(t(cx, "result.back_grid"))
                                                .on_click(move |_, _, cx| {
                                                    let _ = owner.update(cx, |this, cx| {
                                                        this.cell_detail = false;
                                                        this.json_mode = false;
                                                        this.document = None;
                                                        cx.notify();
                                                    });
                                                }),
                                        ),
                                )
                                .child(div().flex_1().min_h_0().min_w_0().child(document.clone())),
                        ),
                    )
                    .into_any_element()
            } else {
                document.clone().into_any_element()
            }
        } else {
            self.grid(cx)
        }
    }
    fn sync_grid(&mut self, cx: &mut Context<Self>) {
        if !self.rows.columns.is_empty()
            && self.target.kind != turbodbn_services::DatabaseKind::Redis
        {
            let widths = crate::grid_metrics::data_widths(
                &self.rows,
                cx.global::<crate::preferences::Preferences>()
                    .general
                    .font_size,
            );
            for (name, width) in self.rows.columns.iter().zip(widths) {
                self.auto_widths.insert(name.clone(), width);
            }
        }

        if let Some(document) = &self.document {
            let rows = self.display_rows();
            document.update(cx, |document, cx| document.set_rows(rows, cx));
        }
        let data = grid_ui::GridDelegate::snapshot(
            self,
            cx.entity().downgrade(),
            cx.global::<crate::preferences::Preferences>()
                .general
                .font_size,
        );
        self.grid_state.update(cx, |table, cx| {
            let columns_changed = table.delegate().column_layout() != data.column_layout();
            table.clear_selection(cx);
            *table.delegate_mut() = data;
            if columns_changed {
                table.refresh(cx);
            } else {
                cx.notify();
            }
        });
        cx.notify();
    }
    fn sync_selection(&mut self, cx: &mut Context<Self>) {
        self.grid_state.update(cx, |table, cx| {
            table.clear_selection(cx);
            table.delegate_mut().selection = self.selected;
            table.delegate_mut().highlight = self.highlight;
            table.delegate_mut().highlight_color = self.highlight_color;
            cx.notify();
        });
        cx.notify();
    }
    fn select_copy_axis(
        &mut self,
        index: usize,
        column: bool,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if column {
            self.copy_selection.rows.clear();
        } else {
            self.copy_selection.columns.clear();
        }
        self.copy_selection.all = false;
        let anchor = self.copy_selection.anchor;
        let set = if column {
            &mut self.copy_selection.columns
        } else {
            &mut self.copy_selection.rows
        };
        if modifiers.shift {
            if !modifiers.control {
                set.clear();
            }
            let start = anchor
                .map(|(r, c)| if column { c } else { r })
                .unwrap_or(index);
            set.extend(start.min(index)..=start.max(index));
        } else {
            if !modifiers.control {
                set.clear();
            }
            if !set.insert(index) {
                set.remove(&index);
            }
            self.copy_selection.anchor = Some(if column { (0, index) } else { (index, 0) });
        }
        self.focus.focus(window);
        self.sync_grid(cx);
    }
    fn copy_selection_tsv(&self, cx: &mut App) {
        let data = self.display_rows();
        let selection = &self.copy_selection;
        let rows = if let Some((a, b)) = selection.rectangle {
            (a.0.min(b.0)..=a.0.max(b.0)).collect::<Vec<_>>()
        } else if selection.all || !selection.columns.is_empty() {
            (0..data.values.len()).collect::<Vec<_>>()
        } else if !selection.rows.is_empty() {
            selection.rows.iter().copied().collect()
        } else {
            self.selected.map(|(r, _)| vec![r]).unwrap_or_default()
        };
        let columns = if let Some((a, b)) = selection.rectangle {
            (a.1.min(b.1)..=a.1.max(b.1)).collect::<Vec<_>>()
        } else if selection.all || !selection.rows.is_empty() {
            (0..data.columns.len()).collect::<Vec<_>>()
        } else if !selection.columns.is_empty() {
            selection.columns.iter().copied().collect()
        } else {
            self.selected.map(|(_, c)| vec![c]).unwrap_or_default()
        };
        let text = rows
            .into_iter()
            .filter_map(|r| data.values.get(r))
            .map(|row| {
                columns
                    .iter()
                    .map(|c| excel_tsv_field(row.get(*c).and_then(|v| v.as_deref()).unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        let text = if selection.all {
            format!(
                "{}\r\n{text}",
                data.columns
                    .iter()
                    .map(|name| excel_tsv_field(name))
                    .collect::<Vec<_>>()
                    .join("\t")
            )
        } else {
            text
        };
        if text.len() > 32 * 1024 * 1024 {
            crate::feedback::error(t(cx, "grid.copy.too_large"), cx);
            return;
        }
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        crate::feedback::success(t(cx, "feedback.copied"), cx);
    }
    fn select_rectangle(
        &mut self,
        anchor: (usize, usize),
        end: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rectangle_dragged = anchor != end;
        self.copy_selection = CopySelection {
            anchor: Some(anchor),
            rectangle: Some((anchor, end)),
            ..Default::default()
        };
        self.selected = Some(end);
        self.focus.focus(window);
        self.sync_grid(cx);
        cx.notify();
    }
    fn select_cell(&mut self, row: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.mongo.is_some() && !self.select_mongo_node(row, col, cx) {
            return;
        }
        self.copy_selection = Default::default();
        self.selected = Some((row, col));
        self.focus.focus(window);
        self.sync_selection(cx);
        if cx.global::<crate::feedback::InspectorSource>().0.as_deref() == Some(self.key.as_str()) {
            self.show_details(Some(row), true, cx);
        }
    }
    fn can_insert(&self) -> bool {
        self.target.mode == Mode::Grid
            && (!self.target.mysql_raw_gbk
                || self
                    .schema
                    .as_ref()
                    .is_some_and(|s| s.columns.iter().any(|c| c.primary)))
            && !self.notebook.as_ref().is_some_and(|n| n.stale)
            && self.target.writable
            && self.target.object.kind == "table"
            && matches!(
                self.target.kind,
                turbodbn_services::DatabaseKind::MySql
                    | turbodbn_services::DatabaseKind::Sqlite
                    | turbodbn_services::DatabaseKind::PostgreSql
            )
            && self.schema.as_ref().is_some_and(|s| {
                self.target.kind != turbodbn_services::DatabaseKind::MySql
                    || turbodbn_services::mysql::transactional_table_ddl(&s.ddl)
            })
    }
    fn can_edit(&self) -> bool {
        (self.can_insert()
            || (self.target.writable
                && self.target.mode == Mode::Grid
                && !self.notebook.as_ref().is_some_and(|n| n.stale)
                && self
                    .schema
                    .as_ref()
                    .is_some_and(|s| turbodbn_services::mysql::myisam_table_ddl(&s.ddl))))
            && self.schema.as_ref().is_some_and(|s| {
                s.columns.iter().any(|c| c.primary)
                    && s.columns.iter().filter(|c| c.primary).all(|c| {
                        !["binary", "blob", "bytea", "float", "double", "real"]
                            .iter()
                            .any(|ty| c.data_type.to_lowercase().contains(ty))
                    })
            })
    }
    fn can_edit_row(&self, row: usize) -> bool {
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            return self.redis_can_edit_row(row);
        }
        if row >= self.rows.values.len() {
            self.can_insert()
        } else {
            self.can_edit()
                && self.schema.as_ref().is_some_and(|schema| {
                    schema
                        .columns
                        .iter()
                        .filter(|column| column.primary)
                        .all(|column| {
                            self.rows
                                .columns
                                .iter()
                                .position(|name| name == &column.name)
                                .and_then(|index| self.rows.values[row].get(index))
                                .is_some_and(Option::is_some)
                        })
                })
        }
    }
    fn add_row(&mut self, duplicate: bool, cx: &mut Context<Self>) {
        if self.busy || !self.can_insert() {
            crate::feedback::error(t(cx, "grid.readonly"), cx);
            return;
        }
        let mut values = BTreeMap::new();
        if duplicate
            && let Some((row, _)) = self.selected
            && let Some(schema) = &self.schema
        {
            let data = self.display_rows();
            for (col, c) in schema
                .columns
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.primary)
            {
                if let Some(value) = data.values.get(row).and_then(|r| r.get(col)) {
                    values.insert(c.name.clone(), value.clone());
                }
            }
        }
        let ix = self.rows.values.len() + self.insert_count;
        self.insert_count += 1;
        self.changes.insert(
            ix,
            Change {
                original: None,
                values: Some(values),
            },
        );
        let column = self
            .schema
            .as_ref()
            .and_then(|s| s.columns.iter().position(|c| !c.primary))
            .unwrap_or(0);
        self.selected = Some((ix, column));
        self.sync_grid(cx);
        self.grid_state.update(cx, |table, cx| {
            table.scroll_to_row(ix, cx);
            table.scroll_to_col(column + 1, cx);
        });
    }
    fn edit_cell(&mut self, row: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            self.selected = Some((row, col));
            self.redis_edit(false, window, cx);
            return;
        }
        if self.mongo.is_some() {
            self.open_mongo_node(row, col, cx);
            return;
        }
        if self.busy || !self.can_edit_row(row) {
            let reason = if self.busy {
                "grid.edit.loading"
            } else if self.notebook.as_ref().is_some_and(|note| {
                note.access_mode == turbodbn_services::access_mode::AccessMode::ReadOnly
            }) {
                "grid.edit.note_readonly"
            } else if self.target.writable
                && self.target.kind == turbodbn_services::DatabaseKind::MySql
                && self.target.object.kind == "table"
                && self.schema.as_ref().is_some_and(|schema| {
                    !turbodbn_services::mysql::transactional_table_ddl(&schema.ddl)
                })
            {
                "grid.edit.innodb"
            } else {
                "grid.readonly"
            };
            crate::feedback::error(t(cx, reason), cx);
            return;
        }
        let Some(name) = self.rows.columns.get(col).cloned() else {
            return;
        };
        let value = self
            .display_rows()
            .values
            .get(row)
            .and_then(|r| r.get(col))
            .cloned()
            .flatten();
        let allow_default = row >= self.rows.values.len();
        let uses_default = allow_default
            && self
                .changes
                .get(&row)
                .and_then(|change| change.values.as_ref())
                .is_none_or(|values| !values.contains_key(&name));
        let column = self
            .schema
            .as_ref()
            .and_then(|s| s.columns.iter().find(|c| c.name == name))
            .cloned()
            .unwrap_or(workbench::Column {
                not_null: None,
                auto_increment: None,
                extra: String::new(),
                name: name.clone(),
                data_type: String::new(),
                comment: String::new(),
                primary: false,
            });
        let restore_value = self
            .rows
            .values
            .get(row)
            .and_then(|r| r.get(col))
            .cloned()
            .unwrap_or_else(|| value.clone());
        let kind = self.target.kind;
        let data_type = column.data_type.as_str();
        let editor = Rc::new(value_ui::ValueInput::new(
            data_type,
            value.clone().unwrap_or_default(),
            true,
            false,
            window,
            cx,
        ));
        let mode = Rc::new(std::cell::Cell::new(if uses_default {
            "default"
        } else if value.is_none() {
            "null"
        } else {
            "value"
        }));
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let field = editor.input.clone();
            let mode = mode.clone();
            let null_mode = mode.clone();
            let default_mode = mode.clone();
            let restore_mode = mode.clone();
            let restore_input = editor.input.clone();
            let restore_value = restore_value.clone();
            let copy_mode = mode.clone();
            let copy_input = editor.input.clone();
            let copy_column = column.clone();
            let view = view.clone();
            let name = name.clone();
            dialog
                .title(name.clone())
                .w(px(640.))
                .on_ok(|_, _, _| false)
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            Button::new("cell-null")
                                .ghost()
                                .small()
                                .icon(IconName::CircleX)
                                .label(t(cx, "grid.null"))
                                .selected(mode.get() == "null")
                                .on_click(move |_, _, cx| {
                                    null_mode.set(if null_mode.get() == "null" {
                                        "value"
                                    } else {
                                        "null"
                                    });
                                    cx.refresh_windows();
                                }),
                        )
                        .child(
                            Button::new("cell-restore")
                                .ghost()
                                .small()
                                .icon(IconName::Undo2)
                                .label(t(cx, "grid.cell.restore"))
                                .on_click(move |_, window, cx| {
                                    restore_input.update(cx, |input, cx| {
                                        input.set_value(
                                            restore_value.clone().unwrap_or_default(),
                                            window,
                                            cx,
                                        )
                                    });
                                    restore_mode.set(if uses_default {
                                        "default"
                                    } else if restore_value.is_none() {
                                        "null"
                                    } else {
                                        "value"
                                    });
                                    crate::feedback::success(t(cx, "grid.cell.restored"), cx);
                                    cx.refresh_windows();
                                }),
                        )
                        .child(
                            Button::new("cell-copy-where")
                                .ghost()
                                .small()
                                .icon(IconName::Copy)
                                .label(t(cx, "grid.cell.copy_where"))
                                .disabled(mode.get() == "default")
                                .on_click(move |_, _, cx| {
                                    let value = copy_input.read(cx).value();
                                    let value = if copy_mode.get() == "null" {
                                        None
                                    } else {
                                        Some(value.as_str())
                                    };
                                    match workbench::cell_where(kind, &copy_column, value) {
                                        Ok(sql) => {
                                            cx.write_to_clipboard(ClipboardItem::new_string(sql));
                                            crate::feedback::success(t(cx, "feedback.copied"), cx);
                                        }
                                        Err(error) => crate::feedback::error(error, cx),
                                    }
                                }),
                        )
                        .when(allow_default, |bar| {
                            bar.child(
                                Button::new("cell-default")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Asterisk)
                                    .label(t(cx, "grid.default"))
                                    .selected(mode.get() == "default")
                                    .on_click(move |_, _, cx| {
                                        default_mode.set(if default_mode.get() == "default" {
                                            "value"
                                        } else {
                                            "default"
                                        });
                                        cx.refresh_windows();
                                    }),
                            )
                        }),
                )
                .child(editor.render(mode.get() != "value", cx))
                .footer(move |_, _, _, cx| {
                    let field = field.clone();
                    let mode = mode.clone();
                    let view = view.clone();
                    let name = name.clone();
                    vec![
                        crate::feedback::footer_actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("apply-cell")
                                    .primary()
                                    .icon(IconName::Check)
                                    .label(t(cx, "grid.apply"))
                                    .on_click(move |_, window, cx| {
                                        let value = if mode.get() == "null" {
                                            None
                                        } else {
                                            Some(field.read(cx).value().to_string())
                                        };
                                        let _ = view.update(cx, |this, cx| {
                                            let original = this.rows.values.get(row).cloned();
                                            if original.as_ref().and_then(|r| r.get(col))
                                                == Some(&value)
                                            {
                                                if let Some(values) = this
                                                    .changes
                                                    .get_mut(&row)
                                                    .and_then(|change| change.values.as_mut())
                                                {
                                                    values.remove(&name);
                                                    if values.is_empty() {
                                                        this.changes.remove(&row);
                                                    }
                                                }
                                                this.sync_grid(cx);
                                                return;
                                            }

                                            let values = this
                                                .changes
                                                .entry(row)
                                                .or_insert_with(|| Change {
                                                    original,
                                                    values: Some(BTreeMap::new()),
                                                })
                                                .values
                                                .get_or_insert_with(BTreeMap::new);
                                            if mode.get() == "default" {
                                                values.remove(&name);
                                            } else {
                                                values.insert(name.clone(), value);
                                            }
                                            this.sync_grid(cx);
                                        });
                                        window.close_dialog(cx);
                                    }),
                            ),
                    ]
                })
        });
    }
    fn can_delete_row(&self, row: usize) -> bool {
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            return false;
        }
        !self
            .schema
            .as_ref()
            .is_some_and(|s| turbodbn_services::mysql::myisam_table_ddl(&s.ddl))
            && self.can_edit_row(row)
            && (row >= self.rows.values.len()
                || self
                    .notebook
                    .as_ref()
                    .is_none_or(|n| n.access_mode.allows_note("delete")))
            && (row >= self.rows.values.len()
                || self.notebook.as_ref().is_none_or(|n| n.source.complete_row))
    }
    fn delete_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.can_delete_row(row) {
            return;
        }
        let view = cx.entity().downgrade();
        crate::feedback::confirm(
            t(cx, "grid.delete.row"),
            t(cx, "grid.delete.body"),
            window,
            cx,
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(original) = this.rows.values.get(row).cloned() {
                        this.changes.insert(
                            row,
                            Change {
                                original: Some(original),
                                values: None,
                            },
                        );
                    } else {
                        this.changes.remove(&row);
                        this.changes = std::mem::take(&mut this.changes)
                            .into_iter()
                            .map(|(i, c)| (if i > row { i - 1 } else { i }, c))
                            .collect();
                        this.insert_count = this.insert_count.saturating_sub(1);
                        this.selected = None;
                    }
                    this.sync_grid(cx);
                });
            },
        );
    }
    fn rollback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        crate::feedback::confirm(
            t(cx, "grid.rollback"),
            t(cx, "grid.rollback.body"),
            window,
            cx,
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.changes.clear();
                    this.insert_count = 0;
                    this.selected = None;
                    this.sync_grid(cx);
                });
            },
        );
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notebook.as_ref().is_some_and(|n| n.stale) {
            crate::feedback::error(t(cx, "notes.results_stale"), cx);
            return;
        }
        let Some(schema) = self.schema.clone() else {
            return;
        };
        let changes = self.changes.values().cloned().collect::<Vec<_>>();
        let sql = match workbench::edit_preview(
            self.target.kind,
            &self.target.database,
            &self.target.object,
            &schema,
            &changes,
        ) {
            Ok(sql) => sql,
            Err(e) => {
                crate::feedback::error(e, cx);
                return;
            }
        };
        let expected_sql = sql.clone();
        let view = cx.entity().downgrade();
        let object = self.target.object.clone();
        crate::feedback::sql_preview(
            sql,
            format!("{}.{}", self.target.database, object.name),
            window,
            cx,
            move |submitted, _, cx| {
                if submitted != expected_sql {
                    crate::feedback::error(t(cx, "grid.preview.changed"), cx);
                    return false;
                }
                view.update(cx, |this, cx| {
                    if this.busy {
                        return false;
                    }
                    this.committing = true;
                    this.request(
                        Action::Commit {
                            object: object.clone(),
                            ddl: schema.ddl.clone(),
                            changes: changes.clone(),
                        },
                        cx,
                    );
                    if !this.busy {
                        this.committing = false;
                    }
                    this.busy
                })
                .unwrap_or(false)
            },
        );
    }
    fn copy(&self, row: usize, col: usize, format: &str, cx: &mut App) {
        if matches!(format, "sql" | "insert" | "update") && self.target.mysql_raw_gbk {
            crate::feedback::error(t(cx, "mysql.gbk.copy_sql_disabled"), cx);
            return;
        }

        if let Some(data) = &self.mongo {
            if let Some(doc) = data.documents.get(row) {
                let value = if format == "cell" {
                    self.rows.columns.get(col).and_then(|k| doc.get(k))
                } else {
                    Some(doc)
                };
                if let Some(value) = value {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        serde_json::to_string_pretty(value).unwrap_or_default(),
                    ));
                    crate::feedback::success(t(cx, "feedback.copied"), cx);
                }
            }
            return;
        }
        if matches!(format, "sql" | "insert" | "update")
            && self
                .notebook
                .as_ref()
                .is_some_and(|n| n.source.object.is_none())
        {
            crate::feedback::error(t(cx, "notes.result_no_table"), cx);
            return;
        }
        let data = self.display_rows();
        if matches!(format, "sql" | "insert" | "update")
            && self.schema.as_ref().is_some_and(|schema| {
                schema.columns.iter().enumerate().any(|(i, c)| {
                    ["blob", "binary", "bytea"]
                        .iter()
                        .any(|ty| c.data_type.to_lowercase().contains(ty))
                        && data
                            .values
                            .get(row)
                            .and_then(|r| r.get(i))
                            .is_some_and(|v| v.is_some())
                })
            })
        {
            crate::feedback::error(t(cx, "grid.copy.binary"), cx);
            return;
        }
        let uses_default = row >= self.rows.values.len()
            && self
                .changes
                .get(&row)
                .and_then(|change| change.values.as_ref())
                .is_some_and(|values| {
                    data.columns
                        .get(col)
                        .is_some_and(|name| !values.contains_key(name))
                });
        let result = if format == "cell" {
            Ok(data
                .values
                .get(row)
                .and_then(|r| r.get(col))
                .and_then(Clone::clone)
                .unwrap_or_else(|| {
                    if uses_default {
                        "DEFAULT".into()
                    } else {
                        "NULL".into()
                    }
                }))
        } else if matches!(format, "sql" | "insert") && row >= self.rows.values.len() {
            match (self.schema.as_ref(), self.changes.get(&row)) {
                (Some(schema), Some(change)) => workbench::edit_preview(
                    self.target.kind,
                    &self.target.database,
                    &self.target.object,
                    schema,
                    std::slice::from_ref(change),
                )
                .map(|sql| format!("{sql};")),
                _ => Err(t(cx, "grid.filter.empty").to_string()),
            }
        } else if format == "update" {
            self.schema
                .as_ref()
                .ok_or("grid.copy.update_requires_key".to_string())
                .and_then(|schema| {
                    workbench::copy_update(
                        self.target.kind,
                        &self.target.database,
                        &self.target.object,
                        schema,
                        &data,
                        &self.rows,
                        row,
                    )
                })
        } else {
            workbench::copy_row(
                self.target.kind,
                &self.target.database,
                &self.target.object,
                &data,
                row,
                format,
            )
        };
        match result {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                crate::feedback::success(t(cx, "feedback.copied"), cx)
            }
            Err(e) => crate::feedback::error(crate::locale::message(cx, &e), cx),
        }
    }
    fn change_query(&mut self, cx: &mut Context<Self>) {
        self.offset = 0;
        self.options.after = None;
        self.anchors.clear();
        self.total = None;
        if self.filter_only {
            if let Some(schema) = &self.schema {
                match workbench::filter_select(
                    self.target.kind,
                    &self.target.database,
                    &self.target.object,
                    schema,
                    self.options.filter.as_ref(),
                ) {
                    Ok(sql) => {
                        self.last_options = self.options.clone();
                        cx.emit(FilterSqlReady(sql));
                    }
                    Err(e) => crate::feedback::error(e, cx),
                }
            }
        } else {
            self.load(cx);
        }
    }
    fn show_details(&self, row: Option<usize>, refresh: bool, cx: &mut App) {
        if let (Some(row), Some(data)) = (row, self.mongo.as_ref()) {
            if let Some(doc) = data.documents.get(row) {
                crate::feedback::details(
                    crate::feedback::DetailRequest {
                        inspector: true,
                        refresh,
                        title: format!(
                            "{}.{} · #{}",
                            self.target.database,
                            self.target.object.name,
                            self.offset + row + 1
                        ),
                        entries: doc
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(key, v)| (key.clone(), turbodbn_core::mongo::summary(v)))
                            .collect(),
                        text: serde_json::to_string_pretty(doc).unwrap_or_default(),
                    },
                    cx,
                );
            }
            return;
        }
        if let Some(row) = row {
            if !refresh {
                cx.global_mut::<crate::feedback::InspectorSource>().0 = Some(self.key.clone());
            }
            let data = self.display_rows();
            let entries = data
                .columns
                .iter()
                .cloned()
                .zip(
                    data.values
                        .get(row)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|v| v.unwrap_or_else(|| "NULL".into())),
                )
                .collect::<Vec<_>>();
            let object = data
                .columns
                .iter()
                .cloned()
                .zip(
                    data.values
                        .get(row)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|v| {
                            v.map(serde_json::Value::String)
                                .unwrap_or(serde_json::Value::Null)
                        }),
                )
                .collect::<serde_json::Map<String, serde_json::Value>>();
            let text = serde_json::to_string_pretty(&vec![object]).unwrap_or_default();
            crate::feedback::details(
                crate::feedback::DetailRequest {
                    inspector: true,
                    refresh,
                    title: format!(
                        "{}.{} · #{}",
                        self.target.database,
                        self.target.object.name,
                        self.offset + row + 1
                    ),
                    entries,
                    text,
                },
                cx,
            );
        } else if let Some(schema) = &self.schema {
            crate::feedback::details(
                structure_details(&self.target.database, &self.target.object, schema),
                cx,
            );
        }
    }
    fn er(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(schema) = &self.schema else {
            return div().child(self.notice.clone()).into_any_element();
        };
        let font = cx
            .global::<crate::preferences::Preferences>()
            .general
            .font_size;
        let longest = schema
            .columns
            .iter()
            .map(|c| unicode_width::UnicodeWidthStr::width(c.name.as_str()))
            .chain(std::iter::once(unicode_width::UnicodeWidthStr::width(
                self.target.object.name.as_str(),
            )))
            .max()
            .unwrap_or(8);
        let width = self
            .widths
            .er_width
            .unwrap_or((longest as f32 * font * 0.65 + 66.).clamp(200., 600.));
        let relations = schema.foreign_keys.values.clone();
        let card = self.render_er_table_card(
            table_cards::ErCard {
                object: self.target.object.clone(),
                columns: schema.columns.clone(),
                scroll: self.er_scroll.clone(),
                width,
                pending: None,
                id: usize::MAX,
            },
            cx,
        );
        div()
            .id("er-diagram")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_x_scroll()
            .v_flex()
            .gap_2()
            .p_3()
            .on_drop(width_ui::drop_width)
            .child(
                div().h_flex().gap_2().child(
                    Button::new("single-er-auto-width")
                        .ghost()
                        .label(t(cx, "er.width.auto"))
                        .on_click(cx.listener(|this, _, _, cx| this.reset_er_width(cx))),
                ),
            )
            .child(card)
            .children(relations.iter().map(|row| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(format!(
                        "→ {}",
                        row.iter()
                            .filter_map(|v| v.as_deref())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    ))
            }))
            .when(relations.is_empty(), |el| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t(cx, "dbwork.er.empty")),
                )
            })
            .into_any_element()
    }
}
impl EventEmitter<PanelEvent> for TableView {}
impl Focusable for TableView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Panel for TableView {
    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if active && self.restored && !self.restore_auto_attempted {
            self.restore_auto_attempted = true;
            cx.defer_in(window, |this, window, cx| this.resume_restored(window, cx));
        }
    }

    fn tab_key(&self, _: &App) -> Option<SharedString> {
        Some(self.key.clone().into())
    }
    fn tab_category(&self, cx: &App) -> Option<SharedString> {
        Some(t(
            cx,
            if self.target.mode == Mode::Grid {
                "tabs.type.data"
            } else {
                "tabs.type.structure"
            },
        ))
    }
    fn close_tab_category(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.clone();
        let mode = if self.target.mode == Mode::Grid {
            crate::tabs::CloseMode::Data
        } else {
            crate::tabs::CloseMode::Structure
        };
        cx.defer(move |cx| crate::tabs::send(key, mode, cx));
    }
    fn toolbar_buttons(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<gpui_component::button::Button>> {
        Some(crate::tabs::new_note_button(self.key.clone(), cx))
    }

    fn panel_name(&self) -> &'static str {
        "table-workspace"
    }
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::tabs::title(
            self.key.clone(),
            IconName::GalleryVerticalEnd,
            self.tab_identity(cx).0,
            cx,
        )
    }
    fn dropdown_menu(
        &mut self,
        menu: gpui_component::menu::PopupMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_component::menu::PopupMenu {
        crate::tabs::opened_notes(menu, &self.key, window, cx)
    }
    fn closable(&self, _: &App) -> bool {
        false
    }
    fn zoomable(&self, _: &App) -> Option<gpui_component::dock::PanelControl> {
        None
    }
}
impl TableView {
    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.restored {
            let profile = self
                .source
                .upgrade()
                .and_then(|s| s.read(cx).note_profile(self.target.connection).cloned());
            return div()
                .v_flex()
                .size_full()
                .p_3()
                .gap_3()
                .when_some(profile, |body, profile| {
                    body.child(crate::connection_choice::identity(&profile))
                })
                .child(format!(
                    "{} / {}",
                    self.target.database, self.target.object.name
                ))
                .child(t(cx, "tabs.restore_hint"))
                .child(
                    Button::new("resume-restored-table")
                        .icon(crate::assets::refresh_icon())
                        .label(t(cx, "tabs.restore_load"))
                        .loading(self.restore_connection.is_some())
                        .disabled(self.restore_connection.is_some())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.resume_restored(window, cx)),
                        ),
                )
                .into_any_element();
        }
        if matches!(self.target.mode, Mode::Compare | Mode::StructureCompare) {
            let compare = self
                .compare_view
                .get_or_insert_with(|| {
                    cx.new(|cx| {
                        crate::table_compare::Comparison::new(
                            self.source.clone(),
                            self.target.clone(),
                            window,
                            cx,
                        )
                    })
                })
                .clone();
            if self.compare_subscription.is_none() {
                self.compare_subscription =
                    Some(cx.subscribe(&compare, |_, _, _: &TableDraftChanged, cx| {
                        cx.emit(TableDraftChanged)
                    }));
            }
            return div().size_full().child(compare).into_any_element();
        }
        if self.filter_only {
            return div()
                .p_3()
                .v_flex()
                .gap_2()
                .child(t(cx, "query_note.filter_hint"))
                .child(self.filter_bar(cx))
                .into_any_element();
        }
        if self.target.mode == Mode::Indexes {
            let indexes = self
                .indexes
                .get_or_insert_with(|| {
                    cx.new(|cx| {
                        crate::index_workbench::Indexes::new(
                            self.source.clone(),
                            self.target.clone(),
                            window,
                            cx,
                        )
                    })
                })
                .clone();
            if self.compare_subscription.is_none() {
                self.compare_subscription = Some(cx.subscribe(
                    &indexes,
                    |this, indexes, _: &TableDraftChanged, cx| {
                        this.index_pending = indexes.read(cx).pending();
                        cx.emit(TableDraftChanged);
                        cx.notify();
                    },
                ));
            }
            return div()
                .size_full()
                .min_h_0()
                .child(indexes)
                .into_any_element();
        }
        if self.target.mode == Mode::Design {
            let designer = self
                .designer
                .get_or_insert_with(|| {
                    cx.new(|cx| {
                        crate::table_designer::Designer::new(
                            self.source.clone(),
                            self.target.clone(),
                            window,
                            cx,
                        )
                    })
                })
                .clone();
            return div()
                .size_full()
                .min_h_0()
                .min_w_0()
                .child(designer)
                .into_any_element();
        }
        if let Some(change) = self.mongo_preview.take() {
            cx.defer_in(window, move |this, window, cx| {
                this.preview_mongo(change, window, cx)
            });
        }
        let default_color = default_highlight_color(cx);
        if self.highlight_color.is_none()
            && self.color_picker.read(cx).value() != Some(default_color)
        {
            self.color_picker
                .update(cx, |picker, cx| picker.set_value(default_color, window, cx));
        }
        for (input, value) in [
            (&self.page_size_input, self.options.page_size.to_string()),
            (
                &self.page_number_input,
                (self.offset / self.options.page_size + 1).to_string(),
            ),
        ] {
            if (self.sync_pager_inputs || !input.read(cx).focus_handle(cx).is_focused(window))
                && input.read(cx).value().as_str() != value
            {
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
        self.sync_pager_inputs = false;
        if self.target.mode == Mode::Grid {
            self.render_grid(cx)
        } else {
            self.render_workspace(window, cx)
        }
    }
}
impl TableView {
    fn grid_copy_action(
        &mut self,
        _: &gpui_component::input::Copy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window)
            || self
                .grid_state
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            self.copy_selection_tsv(cx);
            cx.stop_propagation();
        } else {
            cx.propagate();
        }
    }
    fn grid_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window)
            && !self
                .grid_state
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            return;
        }
        if self.notebook.is_none()
            && self.target.mode == Mode::Grid
            && event.keystroke.key.eq_ignore_ascii_case("f5")
        {
            cx.stop_propagation();
            if !self.changes.is_empty() || self.mongo_pending() {
                crate::feedback::error(t(cx, "grid.pending"), cx);
            } else if !self.busy {
                self.load(cx);
            }
            return;
        }
        if event.keystroke.key.eq_ignore_ascii_case("a") && event.keystroke.modifiers.control {
            self.copy_selection = CopySelection {
                all: true,
                ..Default::default()
            };
            self.sync_grid(cx);
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key.eq_ignore_ascii_case("c") && event.keystroke.modifiers.control {
            self.copy_selection_tsv(cx);
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key.eq_ignore_ascii_case("escape") {
            self.copy_selection = Default::default();
            self.sync_grid(cx);
            cx.stop_propagation();
            return;
        }
        let Some((row, col)) = self.selected else {
            return;
        };
        if event.keystroke.key.eq_ignore_ascii_case("f2") {
            self.edit_cell(row, col, window, cx);
            cx.stop_propagation();
            return;
        }
        let rows = self.rows.values.len() + self.insert_count;
        let cols = self.rows.columns.len();
        if rows == 0 || cols == 0 {
            return;
        }
        let next = match event.keystroke.key.as_str() {
            "left" => (row, col.saturating_sub(1)),
            "right" => (row, (col + 1).min(cols - 1)),
            "up" => (row.saturating_sub(1), col),
            "down" => ((row + 1).min(rows - 1), col),
            _ => return,
        };
        if event.keystroke.modifiers.shift {
            let anchor = self.copy_selection.anchor.unwrap_or((row, col));
            self.select_rectangle(anchor, next, window, cx);
        } else {
            self.select_cell(next.0, next.1, window, cx);
        }
        self.grid_state.update(cx, |table, cx| {
            if !table.visible_range().rows().contains(&next.0) {
                table.scroll_to_row(next.0, cx);
            }
            if !table.visible_range().cols().contains(&(next.1 + 1)) {
                table.scroll_to_col(next.1 + 1, cx);
            }
        });
        cx.stop_propagation();
    }
    fn render_grid(&self, cx: &Context<Self>) -> AnyElement {
        if self.target.kind == turbodbn_services::DatabaseKind::Redis {
            return div()
                .v_flex()
                .size_full()
                .min_h_0()
                .gap_2()
                .p_2()
                .track_focus(&self.focus)
                .capture_action(cx.listener(Self::grid_copy_action))
                .capture_key_down(cx.listener(Self::grid_key))
                .when(self.notebook.is_none(), |body| {
                    body.child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .child(format!("KEY: {}", self.target.object.name)),
                            )
                            .child(
                                Button::new("redis-copy-key")
                                    .ghost()
                                    .icon(IconName::Copy)
                                    .tooltip(t(cx, "redis.copy_key"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            this.target.object.name.clone(),
                                        ));
                                        crate::feedback::success(t(cx, "feedback.copied"), cx);
                                    })),
                            ),
                    )
                })
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .text_sm()
                        .child(
                            div()
                                .flex_1()
                                .h_flex()
                                .gap_2()
                                .child(self.redis_kind.clone())
                                .when(self.notebook.as_ref().is_some_and(|n| n.stale), |v| {
                                    v.child(t(cx, "redis.note.result_stale"))
                                }),
                        )
                        .child(self.redis_ttl_label(cx))
                        .child(
                            Button::new("edit-expiry")
                                .ghost()
                                .icon(IconName::Settings2)
                                .tooltip(t(
                                    cx,
                                    if self.notebook.as_ref().is_some_and(|n| {
                                        n.source.redis.as_ref().is_some_and(|m| m.deadline == -3)
                                    }) {
                                        "redis.note.expiry_guard"
                                    } else {
                                        "redis.ttl.edit"
                                    },
                                ))
                                .disabled(
                                    self.busy
                                        || self.redis_ttl == -2
                                        || !self.redis_note_allowed("update", cx)
                                        || self.notebook.as_ref().is_some_and(|n| {
                                            n.source
                                                .redis
                                                .as_ref()
                                                .is_some_and(|m| m.deadline == -3)
                                        }),
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.redis_expiry(window, cx)
                                    }),
                                ),
                        )
                        .when(self.notebook.is_some(), |bar| {
                            bar.child(
                                Button::new("redis-note-refresh-ttl")
                                    .ghost()
                                    .icon(crate::assets::refresh_icon())
                                    .tooltip(t(cx, "dbwork.refresh"))
                                    .disabled(self.busy || !self.redis_note_allowed("select", cx))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.offset = 0;
                                        this.redis_cursor = "0".into();
                                        if let Some(note) = &mut this.notebook {
                                            note.redis_pages.clear();
                                        }
                                        this.load(cx);
                                    })),
                            )
                        }),
                )
                .child(div().flex_1().min_h_0().child(self.result_content(cx)))
                .child(self.redis_footer(cx))
                .into_any_element();
        }
        let mut body = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .p_2()
            .gap_2()
            .track_focus(&self.focus)
            .capture_action(cx.listener(Self::grid_copy_action))
            .capture_key_down(cx.listener(Self::grid_key));
        if self.query_controls() {
            body = body.child(self.filter_bar(cx));
        }
        body = body.children(self.render_note_status(cx));
        body.child(div().flex_1().min_h_0().child(self.result_content(cx)))
            .child(self.data_toolbar(cx))
            .into_any_element()
    }
    fn render_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.target.mode;
        let mut body = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .p_3()
            .gap_2()
            .track_focus(&self.focus)
            .capture_action(cx.listener(Self::grid_copy_action))
            .capture_key_down(cx.listener(Self::grid_key))
            .when(mode != Mode::Grid, |body| {
                body.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(format!(
                                    "{} / {}",
                                    self.target.database, self.target.object.name
                                )),
                        )
                        .child(
                            Button::new("table-refresh")
                                .ghost()
                                .icon(crate::assets::refresh_icon())
                                .tooltip(t(cx, "dbwork.refresh"))
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                        )
                        .when(!matches!(mode, Mode::Er | Mode::Import), |el| {
                            el.child(
                                Button::new("table-export")
                                    .ghost()
                                    .icon(gpui_component::Icon::default().path("icons/export.svg"))
                                    .label(t(cx, "dbwork.export.page"))
                                    .disabled(self.busy || self.rows.columns.is_empty())
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.export(window, cx)),
                                    ),
                            )
                        }),
                )
            });
        if !matches!(mode, Mode::Er | Mode::Import) && self.query_controls() {
            body = body.child(self.filter_bar(cx));
        }
        body = body.children(self.render_note_status(cx));
        if mode == Mode::Er {
            body = body.child(self.er(cx));
        } else if mode == Mode::Import {
            body = body.child(t(cx, "dbwork.import.notice")).child(
                Button::new("import-csv-file")
                    .icon(gpui_component::Icon::default().path("icons/import.svg"))
                    .label(t(cx, "dbwork.import.csv"))
                    .disabled(self.busy || self.schema.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
            );
        } else {
            body = body
                .child(div().flex_1().min_h_0().child(self.result_content(cx)))
                .child(self.data_toolbar(cx));
        }
        body.when(!self.notice.is_empty() && mode != Mode::Grid, |body| {
            body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(self.notice.clone()),
            )
        })
        .into_any_element()
    }
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.cards_mode() && !self.restored {
            return self.render_cards(cx);
        }

        let body = self.render_body(window, cx);
        div()
            .id(SharedString::from(format!("workbench-pane-{}", self.key)))
            .size_full()
            .min_w_0()
            .min_h_0()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    crate::tabs::layout(crate::tabs::LayoutAction::Activate(this.key.clone()), cx)
                }),
            )
            .child(body)
            .into_any_element()
    }
}

impl TableView {
    fn jump_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if self.busy || !self.changes.is_empty() || self.mongo_pending() {
            return;
        }
        let Some(offset) = page
            .checked_sub(1)
            .and_then(|p| p.checked_mul(self.options.page_size))
            .filter(|offset| *offset <= 10_000_000)
        else {
            crate::feedback::error(t(cx, "grid.pager.invalid_page"), cx);
            return;
        };
        if self
            .total
            .is_some_and(|n| page as u64 > n.div_ceil(self.options.page_size as u64).max(1))
        {
            crate::feedback::error(t(cx, "grid.pager.invalid_page"), cx);
            return;
        }
        self.offset = offset;
        self.options.after = self.anchors.get(&offset).cloned().flatten();
        self.load(cx);
    }
    fn apply_pager_input(&mut self, size: bool, cx: &mut Context<Self>) {
        if self.busy || !self.changes.is_empty() || self.mongo_pending() {
            return;
        }
        let input = if size {
            &self.page_size_input
        } else {
            &self.page_number_input
        };
        let value = input.read(cx).value().trim().parse::<usize>().ok();
        if size {
            let Some(value) =
                value.filter(|value| (1..=workbench::MAX_GRID_PAGE_SIZE).contains(value))
            else {
                crate::feedback::error(t(cx, "grid.pager.invalid_size"), cx);
                return;
            };
            if value != self.options.page_size {
                self.options.page_size = value;
                self.offset = 0;
                self.options.after = None;
                self.anchors.clear();
                self.load(cx);
            }
        } else if let Some(page) = value {
            self.jump_page(page, cx);
        } else {
            crate::feedback::error(t(cx, "grid.pager.invalid_page"), cx);
        }
    }
    fn data_toolbar(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .h_flex()
            .items_center()
            .gap_1()
            .h(px(32.))
            .flex_shrink_0()
            .min_w_0()
            .text_xs()
            .whitespace_nowrap()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("data-toolbar-controls")
                    .h_flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .gap_1()
                    .child(self.document_controls(cx))
                    .child(self.toolbar_actions(cx))
                    .child(self.toolbar_pager(cx))
                    .child(self.toolbar_highlight(cx)),
            )
            .when(self.notebook.is_some(), |el| {
                el.child(
                    Button::new("clear-note-results")
                        .small()
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip(t(cx, "notes.clear_results_help"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ClearNoteResults))),
                )
            })
            .child(self.toolbar_statistics(cx))
            .into_any_element()
    }
    fn toolbar_actions(&self, cx: &Context<Self>) -> AnyElement {
        let editable = self.mongo.is_none()
            && self.target.mode == Mode::Grid
            && self.notebook.as_ref().is_none_or(|n| n.source.editable);
        let locked = self.busy || !self.changes.is_empty() || self.mongo_pending();
        div()
            .h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                Button::new("grid-toolbar-refresh")
                    .ghost()
                    .small()
                    .icon(crate::assets::refresh_icon())
                    .tooltip(t(cx, "dbwork.refresh"))
                    .disabled(locked)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.total = None;
                        this.anchors.clear();
                        this.options.after = None;
                        this.load(cx);
                    })),
            )
            .when(self.notebook.is_some() && self.busy, |bar| {
                bar.child(
                    Button::new("note-grid-stop")
                        .ghost()
                        .small()
                        .icon(gpui_component::Icon::default().path("icons/stop.svg"))
                        .tooltip(t(cx, "notes.stop"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_result(false, cx))),
                )
            })
            .when(editable, |bar| {
                bar.child(
                    Button::new("grid-add")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .tooltip(t(cx, "grid.add"))
                        .disabled(self.busy || !self.can_insert())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_row(false, cx);
                            this.focus.focus(window);
                        })),
                )
            })
            .when(editable, |bar| {
                bar.child(
                    Button::new("grid-duplicate")
                        .ghost()
                        .small()
                        .icon(IconName::Copy)
                        .tooltip(t(cx, "grid.duplicate"))
                        .disabled(self.busy || self.selected.is_none() || !self.can_insert())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_row(true, cx);
                            this.focus.focus(window);
                        })),
                )
            })
            .when(editable, |bar| {
                bar.child(
                    Button::new("grid-submit")
                        .ghost()
                        .small()
                        .icon(IconName::Check)
                        .tooltip(t(cx, "grid.submit"))
                        .selected(!self.changes.is_empty())
                        .disabled(self.busy || self.changes.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                )
                .child(
                    Button::new("grid-rollback")
                        .ghost()
                        .small()
                        .icon(IconName::Undo2)
                        .tooltip(t(cx, "grid.rollback"))
                        .selected(!self.changes.is_empty())
                        .disabled(self.busy || self.changes.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| this.rollback(window, cx))),
                )
            })
            .child(
                Button::new("grid-export")
                    .ghost()
                    .small()
                    .icon(gpui_component::Icon::default().path("icons/export.svg"))
                    .tooltip(t(cx, "dbwork.export.page"))
                    .disabled(self.busy || self.rows.columns.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.export(window, cx))),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(16.))
                    .mx_1()
                    .bg(cx.theme().border)
                    .flex_shrink_0(),
            )
            .into_any_element()
    }
    fn toolbar_pager(&self, cx: &Context<Self>) -> AnyElement {
        let locked = self.busy || !self.changes.is_empty() || self.mongo_pending();
        div()
            .h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                div()
                    .id("page-size-tip")
                    .flex_shrink_0()
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(cx, "grid.pager.size"))
                            .build(window, cx)
                    })
                    .child(
                        Input::new(&self.page_size_input)
                            .cleanable(!locked)
                            .small()
                            .w(px(64.))
                            .disabled(locked),
                    ),
            )
            .child(
                Button::new("page-first")
                    .ghost()
                    .small()
                    .icon(gpui_component::Icon::default().path("icons/page-first.svg"))
                    .tooltip(t(cx, "grid.pager.first"))
                    .disabled(locked || self.offset == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.jump_page(1, cx))),
            )
            .child(
                Button::new("page-previous")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronLeft)
                    .tooltip(t(cx, "grid.toolbar.previous"))
                    .disabled(locked || self.offset == 0)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let previous = this.offset / this.options.page_size;
                        let page = this
                            .total
                            .map(|n| {
                                (n.div_ceil(this.options.page_size as u64).max(1))
                                    .min(previous as u64) as usize
                            })
                            .unwrap_or(previous);
                        this.jump_page(page, cx)
                    })),
            )
            .child(
                div()
                    .id("page-number-tip")
                    .flex_shrink_0()
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(cx, "grid.pager.jump"))
                            .build(window, cx)
                    })
                    .child(
                        Input::new(&self.page_number_input)
                            .cleanable(!locked)
                            .small()
                            .w(px(64.))
                            .disabled(locked),
                    ),
            )
            .child(
                Button::new("page-next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronRight)
                    .tooltip(t(cx, "grid.toolbar.next"))
                    .disabled(locked || !self.more)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.jump_page(this.offset / this.options.page_size + 2, cx)
                    })),
            )
            .child(
                Button::new("page-last")
                    .ghost()
                    .small()
                    .icon(gpui_component::Icon::default().path("icons/page-last.svg"))
                    .tooltip(t(
                        cx,
                        if self.total.is_none() {
                            "grid.pager.last_unknown"
                        } else {
                            "grid.pager.last"
                        },
                    ))
                    .disabled(
                        locked
                            || self.total.is_none()
                            || self.total.is_some_and(|n| {
                                self.offset as u64 / self.options.page_size as u64 + 1
                                    == n.div_ceil(self.options.page_size as u64).max(1)
                            }),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(n) = this.total
                            && let Ok(page) =
                                usize::try_from(n.div_ceil(this.options.page_size as u64).max(1))
                        {
                            this.jump_page(page, cx);
                        }
                    })),
            )
            .into_any_element()
    }
    fn toolbar_highlight(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                div()
                    .id("grid-highlight-controls")
                    .h_flex()
                    .gap_0()
                    .child(
                        Button::new("grid-highlight")
                            .small()
                            .ghost()
                            .selected(self.highlight)
                            .icon(gpui_component::Icon::default().path("icons/focus-cross.svg"))
                            .tooltip(t(cx, "grid.highlight"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.highlight = !this.highlight;
                                this.sync_selection(cx);
                            })),
                    )
                    .child(
                        div()
                            .id("grid-highlight-color")
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(t(cx, "grid.highlight.color"))
                                    .build(window, cx)
                            })
                            .child(
                                ColorPicker::new(&self.color_picker)
                                    .small()
                                    .icon(IconName::ChevronDown)
                                    .anchor(Corner::BottomLeft)
                                    .featured_colors(
                                        [
                                            0xeab308, 0x22c55e, 0x06b6d4, 0x3b82f6, 0xa855f7,
                                            0xf43f5e,
                                        ]
                                        .into_iter()
                                        .map(|v| rgb(v).into())
                                        .collect(),
                                    ),
                            ),
                    )
                    .when(self.highlight_color.is_some(), |el| {
                        el.child(
                            Button::new("reset-highlight-color")
                                .small()
                                .ghost()
                                .icon(IconName::Undo2)
                                .tooltip(t(cx, "grid.highlight.default"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.highlight_color = None;
                                    this.color_picker.update(cx, |picker, cx| {
                                        picker.set_value(default_highlight_color(cx), window, cx)
                                    });
                                    this.sync_selection(cx);
                                })),
                        )
                    }),
            )
            .when(!self.changes.is_empty(), |bar| {
                bar.child(div().flex_shrink_0().text_color(cx.theme().warning).child(
                    crate::locale::tr(
                        cx,
                        "grid.toolbar.pending",
                        &[("count", &self.changes.len().to_string())],
                    ),
                ))
            })
            .into_any_element()
    }
    fn toolbar_statistics(&self, cx: &Context<Self>) -> AnyElement {
        let details = format!(
            "{} / {}\n{}\n{}",
            self.target.database,
            self.target.object.name,
            crate::locale::tr(
                cx,
                "grid.status",
                &[
                    ("rows", &self.rows.values.len().to_string()),
                    ("ms", &crate::duration::elapsed(self.elapsed_ms)),
                    (
                        "cell",
                        &self
                            .selected
                            .map(|(r, c)| format!("{}, {}", self.offset + r + 1, c + 1))
                            .unwrap_or_else(|| "—".into())
                    ),
                    ("pending", &self.changes.len().to_string())
                ]
            ),
            t(
                cx,
                if self.keyset {
                    "grid.paging.cursor"
                } else {
                    "grid.paging.offset"
                }
            )
        );
        div()
            .h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(
                Button::new("grid-count")
                    .ghost()
                    .small()
                    .icon(gpui_component::Icon::default().path("icons/row-count.svg"))
                    .tooltip(t(cx, "grid.count"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.request(
                            Action::Count {
                                object: this.target.object.clone(),
                                filter: this.options.filter.clone(),
                            },
                            cx,
                        )
                    })),
            )
            .when(self.busy, |el| {
                el.child(
                    div()
                        .h_flex()
                        .gap_1()
                        .child(gpui_component::spinner::Spinner::new().small())
                        .child(t(
                            cx,
                            if self.counting {
                                "grid.count.loading"
                            } else {
                                "dbwork.loading"
                            },
                        )),
                )
            })
            .child({
                let tip = crate::locale::tr(
                    cx,
                    "grid.toolbar.rows",
                    &[
                        ("rows", &self.rows.values.len().to_string()),
                        (
                            "total",
                            &self
                                .total
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| t(cx, "grid.pager.unknown").to_string()),
                        ),
                    ],
                );
                div()
                    .id("grid-row-counts")
                    .flex_shrink_0()
                    .child(format!(
                        "{} / {}",
                        self.rows.values.len(),
                        self.total
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "—".into())
                    ))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
            })
            .child(
                div()
                    .id("grid-toolbar-details")
                    .flex_shrink_0()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::duration::elapsed(self.elapsed_ms))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(details.clone()).build(window, cx)
                    }),
            )
            .into_any_element()
    }
}

pub(super) fn default_highlight_color(cx: &App) -> Hsla {
    rgb(if cx.theme().mode.is_dark() {
        0x7395b8
    } else {
        0xeab308
    })
    .into()
}

pub(crate) fn structure_details(
    database: &str,
    object: &workbench::Object,
    schema: &Schema,
) -> crate::feedback::DetailRequest {
    crate::feedback::DetailRequest {
        inspector: false,
        refresh: false,
        title: if object.schema.is_empty() {
            format!("{database}.{}", object.name)
        } else {
            format!("{database}.{}.{}", object.schema, object.name)
        },
        entries: schema
            .columns
            .iter()
            .map(|c| {
                let mut value = c.data_type.clone();
                if c.primary {
                    value.push_str(" · PRIMARY KEY");
                }
                if !c.comment.is_empty() {
                    value.push_str(" · ");
                    value.push_str(&c.comment);
                }
                (c.name.clone(), value)
            })
            .collect(),
        text: schema.ddl.clone(),
    }
}
/// Write only after the native save picker. IO stays off the rendering thread.
pub fn save_text<T: 'static>(text: String, name: &str, window: &mut Window, cx: &mut Context<T>) {
    let directory = dirs::document_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    let pick = cx.prompt_for_new_path(&directory, Some(name));
    cx.spawn_in(window, async move |_, cx| {
        if let Ok(Ok(Some(path))) = pick.await {
            let result = cx
                .background_executor()
                .spawn(async move { std::fs::write(path, text).map_err(|e| e.to_string()) })
                .await;
            let _ = cx.update(|_, cx| match result {
                Ok(()) => crate::feedback::success(t(cx, "feedback.file.saved"), cx),
                Err(error) => crate::feedback::error(error, cx),
            });
        }
    })
    .detach();
}
