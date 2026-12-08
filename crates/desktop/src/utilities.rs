use crate::{assets::tool_icon, locale::t};
use gpui::{prelude::*, *};
use gpui_component::IconName;
use gpui_component::{
    ActiveTheme, Disableable, Selectable, Sizable, StyledExt, WindowExt,
    button::{Button, ButtonVariants},
    dock::{Panel, PanelEvent},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
};
use std::{collections::HashSet, ops::Range, sync::Arc};
use turbodbn_services::utilities as engine;
#[path = "text_tool.rs"]
mod text_tool;
const TEXT_TOOL: usize = 9;
const PASSWORD_TOOL: usize = 10;
const ID_TOOL: usize = 11;
#[path = "generator_tools.rs"]
mod generator_tools;

fn key_slot(signing: bool) -> (&'static str, &'static str, uuid::Uuid) {
    if signing {
        (
            "signing-key.json",
            "signing-key",
            uuid::Uuid::from_u128(0xb76c0b716084489d807cac4da86a79cb),
        )
    } else {
        (
            "tool-secrets.json",
            "tool-secrets",
            uuid::Uuid::from_u128(0xd988c321a0ef43b58342a668f59ddca9),
        )
    }
}

pub fn selection_menu(mut menu: PopupMenu, input: Entity<InputState>, cx: &App) -> PopupMenu {
    let range = input.read(cx).selection_byte_range();
    if range.is_empty() {
        return menu;
    }
    let value = input.read(cx).value();
    let text = value[range].to_string();
    for (mode, key) in [
        (0, "tools.json_string"),
        (1, "tools.url_encode"),
        (2, "tools.url_decode"),
        (3, "tools.form_decode"),
    ] {
        let text = text.clone();
        menu = menu.item(PopupMenuItem::new(t(cx, key)).on_click(move |_, _, cx| {
            match engine::selection(&text, mode) {
                Ok(value) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(value));
                    crate::feedback::success(t(cx, "tools.copied"), cx);
                }
                Err(error) => failure(&error, cx),
            }
        }));
    }
    menu
}
const KEYS: [&str; 12] = [
    "tools.compare",
    "tools.jwt",
    "tools.timestamp",
    "tools.hash",
    "tools.json",
    "tools.cron",
    "tools.image",
    "tools.qr",
    "tools.http",
    "tools.text_processing",
    "tools.password_tool",
    "tools.id_tool",
];
pub fn card(cx: &App) -> Div {
    div()
        .v_flex()
        .gap_2()
        .p_3()
        .border_1()
        .border_color(cx.theme().border)
        .rounded_md()
        .child(t(cx, "tools.title"))
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .gap_2()
                .children(tool_entries().map(|(index, key)| {
                    Button::new(("tool-card", index))
                        .ghost()
                        .icon(tool_icon(index))
                        .label(t(cx, key))
                        .on_click(move |_, _, cx| {
                            crate::tabs::layout(crate::tabs::LayoutAction::Tool(index), cx)
                        })
                })),
        )
}
#[derive(Default)]
struct JsonPreview {
    lines: Vec<JsonLine>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

struct JsonLine {
    text: String,
    offset: usize,
    end: Option<usize>,
}

impl JsonPreview {
    fn new(text: &str, theme: &gpui_component::highlighter::HighlightTheme) -> Self {
        use gpui_component::{Rope, highlighter::SyntaxHighlighter};

        let mut syntax = SyntaxHighlighter::new("json");
        syntax.update(None, &Rope::from_str(text));
        let highlights = syntax.styles(&(0..text.len()), theme);
        let mut lines: Vec<JsonLine> = Vec::new();
        let mut openings = Vec::new();
        let mut offset = 0;
        for line in text.lines() {
            // The pretty serializer puts each nonempty container's delimiters
            // on separate lines. Quoted values always end with a quote or comma.
            let trimmed = line.trim();
            let index = lines.len();
            if trimmed.starts_with(['}', ']'])
                && let Some(opening) = openings.pop()
            {
                let opening: &mut JsonLine = &mut lines[opening];
                opening.end = Some(index);
            }
            if trimmed.ends_with(['{', '[']) {
                openings.push(index);
            }
            lines.push(JsonLine {
                text: line.to_owned(),
                offset,
                end: None,
            });
            offset += line.len() + 1;
        }
        Self { lines, highlights }
    }
}

pub struct Tools {
    focus: FocusHandle,
    http: Entity<crate::http_tool::HttpTool>,
    time: Entity<crate::time_tool::TimeTool>,
    text: Entity<text_tool::TextTool>,
    passwords: Entity<generator_tools::Generator>,
    ids: Entity<generator_tools::Generator>,
    signing: bool,
    sign_url: Entity<InputState>,
    sign_rule: Entity<InputState>,
    sign_key: Entity<InputState>,
    sign_output: Entity<InputState>,
    sign_status: Option<SharedString>,
    sign_comparison: Option<engine::generate::SignComparison>,
    window: AnyWindowHandle,
    kind: usize,
    input: Entity<InputState>,
    right: Entity<InputState>,
    key: Entity<InputState>,
    output: Entity<InputState>,
    search: Entity<InputState>,
    option: String,
    hash_mode: engine::HashMode,
    hash_base64: bool,
    hash_uppercase: bool,
    hashes: Vec<String>,
    json_input: Entity<InputState>,
    json_output: String,
    json_preview: JsonPreview,
    json_list: ListState,
    json_rows: Vec<usize>,
    json_folded: HashSet<usize>,
    json_selection: Option<((usize, usize), (usize, usize))>,
    json_indent: &'static str,
    json_sorted: bool,
    json_output_visible: bool,
    task: Option<Task<()>>,
    sequence: u64,
    busy: bool,
    diff: Vec<engine::DiffLine>,
    diff_list: ListState,
    diff_inline: bool,
    diff_expanded: bool,
    diff_copy: String,
    key_loaded: bool,
    utc: bool,
    image: Option<Arc<Image>>,
    image_bytes: Option<Vec<u8>>,
    pasted_image: Option<Arc<Vec<u8>>>,
    qr_format: Option<engine::QrFormat>,
    status: SharedString,
    _subs: Vec<Subscription>,
    scroll: ScrollHandle,
}
impl Tools {
    pub fn new(
        operation_output: Entity<crate::chat::AiLog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let right = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t(cx, "tools.secret"))
        });
        let output = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.search")));
        let json_input = cx.new(|cx| InputState::new(window, cx).code_editor("json"));
        let mut subs = Vec::new();
        subs.push(cx.subscribe(&input, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if !field.read(cx).value().is_empty() {
                    this.pasted_image = None;
                }
                this.schedule(cx);
            }
        }));
        for field in [&right, &key, &json_input] {
            subs.push(cx.subscribe(field, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule(cx);
                }
            }));
        }
        subs.push(cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()));
        for field in [&input, &right, &json_input] {
            let weak = field.downgrade();
            let owner = cx.entity().downgrade();
            field.update(cx, |state, _| {
                state.set_context_menu_extension(move |mut menu, window, cx| {
                    let Some(field) = weak.upgrade() else {
                        return menu;
                    };
                    menu = if owner
                        .upgrade()
                        .is_some_and(|owner| owner.read(cx).kind == 0)
                    {
                        text_tool::editor_menu(menu, &field, window, cx)
                    } else {
                        selection_menu(menu, field.clone(), cx)
                    };
                    for (url, label) in [(true, "tools.format_url"), (false, "tools.format_sql")] {
                        let field = field.clone();
                        menu = menu.item(PopupMenuItem::new(t(cx, label)).on_click(
                            move |_, window, cx| {
                                let text = field.read(cx).value().to_string();
                                match engine::format(&text, url) {
                                    Ok(value) => field.update(cx, |input, cx| {
                                        let end = input.value().encode_utf16().count();
                                        input.replace_text_in_range(
                                            Some(0..end),
                                            &value,
                                            window,
                                            cx,
                                        )
                                    }),
                                    Err(error) => failure(&error, cx),
                                }
                            },
                        ));
                    }
                    menu
                })
            });
        }
        let sign_url = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let sign_rule = cx
            .new(|cx| InputState::new(window, cx).placeholder("MD5(GameType+ServerID+{signKey})"));
        let sign_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(crate::locale::tr(
                    cx,
                    "tools.sign_key",
                    &[("variable", "{signKey}")],
                ))
        });
        let sign_output = cx.new(|cx| InputState::new(window, cx));
        for field in [&sign_url, &sign_rule, &sign_key] {
            subs.push(
                cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.sign_status = None;
                        this.sign_comparison = None;
                        this.sign_output
                            .update(cx, |output, cx| output.set_value("", window, cx));
                        cx.notify();
                    }
                }),
            );
        }
        Self {
            focus: cx.focus_handle(),
            http: cx.new(|cx| crate::http_tool::HttpTool::new(operation_output, window, cx)),
            window: window.window_handle(),
            text: cx.new(|cx| text_tool::TextTool::new(window, cx)),
            passwords: cx.new(|cx| generator_tools::Generator::new(true, window, cx)),
            ids: cx.new(|cx| generator_tools::Generator::new(false, window, cx)),
            signing: false,
            sign_url,
            sign_rule,
            sign_key,
            sign_output,
            sign_status: None,
            sign_comparison: None,
            time: cx.new(|cx| crate::time_tool::TimeTool::new(window, cx)),
            kind: 0,
            input,
            right,
            key,
            output,
            search,
            option: String::new(),
            hash_mode: engine::HashMode::Plain,
            hash_base64: false,
            hash_uppercase: false,
            hashes: Vec::new(),
            json_input,
            json_output: String::new(),
            json_preview: JsonPreview::default(),
            json_list: ListState::new(0, ListAlignment::Top, px(200.)),
            json_rows: Vec::new(),
            json_folded: HashSet::new(),
            json_selection: None,
            json_indent: "    ",
            json_sorted: false,
            json_output_visible: true,
            task: None,
            sequence: 0,
            busy: false,
            diff: vec![],
            diff_list: ListState::new(0, ListAlignment::Top, px(200.)),
            diff_inline: false,
            diff_expanded: false,
            diff_copy: String::new(),
            key_loaded: false,
            utc: false,
            image: None,
            image_bytes: None,
            pasted_image: None,
            qr_format: None,
            status: "".into(),
            _subs: subs,
            scroll: ScrollHandle::new(),
        }
    }
    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let kind = index.min(ID_TOOL);
        if self.kind != kind {
            self.pasted_image = None;
        }
        self.kind = kind;
        if self.kind == 3 && !self.key_loaded {
            self.key_loaded = true;
            let owner = cx.entity().downgrade();
            let handle = self.window;
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.load_key(false, window, cx));
                });
            });
        }
        self.option = match self.kind {
            2 => "auto",
            5 => "5",
            7 => "decode",
            _ => "",
        }
        .into();
        self.schedule(cx);
    }
    fn schedule(&mut self, cx: &mut Context<Self>) {
        if matches!(self.kind, 2 | 8 | TEXT_TOOL | PASSWORD_TOOL | ID_TOOL) {
            if self.kind == 8 {
                self.http.update(cx, |http, cx| http.load_saved(cx));
            }
            self.sequence += 1;
            self.task = None;
            self.busy = false;
            cx.notify();
            return;
        }
        self.sequence += 1;
        let sequence = self.sequence;
        let kind = engine::KINDS[self.kind];
        let input = if kind == "json" {
            &self.json_input
        } else {
            &self.input
        };
        let input = input.read(cx).value().to_string();
        let json_indent = self.json_indent;
        let json_sorted = self.json_sorted;
        let json_theme = cx.theme().highlight_theme.clone();
        let hash_mode = self.hash_mode;
        let hash_encoding = if self.hash_base64 {
            engine::HashEncoding::Base64
        } else if self.hash_uppercase {
            engine::HashEncoding::UpperHex
        } else {
            engine::HashEncoding::Hex
        };
        let right = if self.kind == 5 {
            if self.utc {
                "UTC".into()
            } else {
                "Local".into()
            }
        } else {
            self.right.read(cx).value().to_string()
        };
        let key = self.key.read(cx).value().to_string();
        let option = self.option.clone();
        let pasted_image = self.pasted_image.clone();
        self.busy = true;
        let handle = self.window;
        self.task = Some(cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(bytes) = pasted_image {
                        let result = if kind == "qr" && option != "generate" {
                            engine::decode_qr_image(&bytes, &option)
                        } else if kind == "image" {
                            engine::image_output(&bytes)
                        } else {
                            Ok(engine::Output {
                                text: String::new(),
                                image: None,
                                qr_format: None,
                            })
                        };
                        return result.map(|output| (output, vec![], vec![], None));
                    }
                    if input.trim().is_empty()
                        && matches!(kind, "jwt" | "json" | "cron" | "image" | "qr")
                    {
                        return Ok((
                            engine::Output {
                                text: String::new(),
                                image: None,
                                qr_format: None,
                            },
                            vec![],
                            vec![],
                            None,
                        ));
                    }
                    let diff = if kind == "compare" {
                        engine::diff_lines(&input, &right)?
                    } else {
                        vec![]
                    };
                    let output = |text| engine::Output {
                        text,
                        image: None,
                        qr_format: None,
                    };
                    match kind {
                        "hash" => engine::HASH_ALGORITHMS
                            .iter()
                            .map(|name| {
                                engine::hash_text(name, &input, &key, hash_mode, hash_encoding)
                            })
                            .collect::<Result<Vec<_>, _>>()
                            .map(|hashes| (output(String::new()), diff, hashes, None)),
                        "json" => {
                            let indent = if json_indent.is_empty() {
                                "  "
                            } else {
                                json_indent
                            };
                            let pretty = engine::format_json(&input, indent, json_sorted)?;
                            let preview = JsonPreview::new(&pretty, &json_theme);
                            let text = if json_indent.is_empty() {
                                engine::format_json(&input, "", json_sorted)?
                            } else {
                                pretty
                            };
                            Ok((output(text), diff, vec![], Some(preview)))
                        }
                        _ => engine::run(kind, &input, &right, &option, &key)
                            .map(|output| (output, diff, vec![], None)),
                    }
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                if this.sequence != sequence {
                    return;
                }
                this.busy = false;
                this.image = None;
                this.image_bytes = None;
                this.qr_format = None;
                let out = this.output.clone();
                match result {
                    Ok((value, diff, hashes, json_preview)) => {
                        if kind == "json" {
                            this.set_json_result(value.text, json_preview.unwrap_or_default());
                            this.status = "".into();
                            cx.notify();
                            return;
                        }
                        if kind == "hash" {
                            this.hashes = hashes;
                        }
                        if kind == "compare" {
                            this.diff_list
                                .splice(0..this.diff_list.item_count(), diff.len());
                            this.diff = diff;
                            this.diff_copy.clone_from(&value.text);
                        }
                        this.status = if kind == "qr"
                            && value.text.is_empty()
                            && value.image.is_some()
                        {
                            t(
                                cx,
                                match value.qr_format {
                                    Some(engine::QrFormat::WeChat) => "tools.qr_wechat_detected",
                                    Some(engine::QrFormat::Douyin) => "tools.qr_douyin_detected",
                                    _ => "tools.qr_unrecognized",
                                },
                            )
                        } else {
                            "".into()
                        };
                        this.qr_format = value.qr_format;
                        this.image_bytes = value.image;
                        this.image = this
                            .image_bytes
                            .as_ref()
                            .map(|b| Arc::new(Image::from_bytes(ImageFormat::Png, b.clone())));
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| {
                                out.update(cx, |out, cx| out.set_value(value.text, window, cx))
                            });
                        });
                    }
                    Err(error) => {
                        if kind == "json" {
                            this.set_json_result(String::new(), JsonPreview::default());
                            this.status = crate::locale::message(cx, &error);
                            cx.notify();
                            return;
                        }
                        if kind == "hash" {
                            this.hashes.clear();
                        }
                        if kind == "compare" {
                            this.diff_list.splice(0..this.diff_list.item_count(), 0);
                            this.diff.clear();
                            this.diff_copy.clear();
                        }
                        this.status = crate::locale::message(cx, &error);
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| {
                                out.update(cx, |out, cx| out.set_value("", window, cx))
                            });
                        });
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn save_image(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bytes) = self.image_bytes.clone() else {
            return;
        };
        let directory = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
        let chosen = cx.prompt_for_new_path(&directory, Some("utility-image.png"));
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Write;
                    let mut file = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .map_err(|_| ())?;
                    file.write_all(&bytes).map_err(|_| ())
                })
                .await;
            let _ = handle.update(cx, |_, _, cx| match result {
                Ok(()) => crate::feedback::success(t(cx, "tools.image_saved"), cx),
                Err(()) => failure("tools.invalid", cx),
            });
        })
        .detach();
    }
    fn dropped_image(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.kind, 6 | 7) {
            return;
        }
        if self.kind == 7 && self.option == "generate" {
            self.option = "decode".into();
        }
        let handle = window.window_handle();
        let field = self.input.clone();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if std::fs::metadata(&path).map_err(|_| ())?.len() > engine::LIMIT as u64 {
                        return Err(());
                    }
                    std::fs::read(path)
                        .map(|b| engine::base64_image(&b))
                        .map_err(|_| ())
                })
                .await;
            let _ = handle.update(cx, |_, window, cx| match result {
                Ok(text) => field.update(cx, |f, cx| f.set_value(text, window, cx)),
                Err(()) => failure("tools.invalid", cx),
            });
        })
        .detach();
    }
    fn paste_clipboard(
        &mut self,
        images_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (native, error) = match crate::cell::markdown_tools::clipboard_screenshot() {
            Ok(image) => (image, None),
            Err(error) => (None, Some(error)),
        };
        let clipboard = native.is_none().then(|| cx.read_from_clipboard()).flatten();
        let image = native.or_else(|| {
            clipboard
                .as_ref()?
                .entries()
                .iter()
                .find_map(|entry| match entry {
                    ClipboardEntry::Image(image) => Some(image.bytes.clone()),
                    _ => None,
                })
        });
        if let Some(bytes) = image {
            if self.kind == 7 && self.option == "generate" {
                self.option = "decode".into();
            }
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.pasted_image = Some(Arc::new(bytes));
            self.schedule(cx);
            return true;
        }
        if let [path] = crate::cell::markdown_tools::clipboard_image_files().as_slice() {
            self.dropped_image(path.clone(), window, cx);
            return true;
        }
        if !images_only && let Some(text) = clipboard.and_then(|item| item.text()) {
            self.pasted_image = None;
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
            return true;
        }
        if let Some(error) = error {
            crate::feedback::error(crate::locale::message(cx, &error), cx);
            return true;
        }
        false
    }
    fn import_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(cx, "tools.open_image")),
        });
        cx.spawn_in(window, async move |owner, cx| {
            let Ok(Ok(Some(paths))) = files.await else {
                return;
            };
            let Some(path) = paths.first().cloned() else {
                return;
            };
            let _ = owner.update_in(cx, |this, window, cx| this.dropped_image(path, window, cx));
        })
        .detach();
    }
    fn clear_saved_key(&self, signing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (file, namespace, _) = key_slot(signing);
        crate::feedback::confirm(
            t(cx, "tools.clear_key"),
            t(cx, "tools.clear_key_confirm"),
            window,
            cx,
            move |_, cx| {
                let path = crate::preferences::Preferences::path();
                cx.spawn(async move |cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let path = path.map_err(|_| ())?;
                            crate::app_store::save(
                                &path.with_file_name(file),
                                namespace,
                                &Vec::<u8>::new(),
                                16384,
                            )
                            .map_err(|_| ())
                        })
                        .await;
                    let _ = cx.update(|cx| match result {
                        Ok(()) => crate::feedback::success(t(cx, "tools.key_cleared"), cx),
                        Err(()) => failure("tools.key_failed", cx),
                    });
                })
                .detach();
            },
        );
    }
    fn save_key(&self, signing: bool, cx: &mut Context<Self>) {
        let (file, namespace, id) = key_slot(signing);
        let key = if signing { &self.sign_key } else { &self.key }
            .read(cx)
            .value()
            .to_string();
        if key.is_empty() || key.len() > 4096 {
            failure("tools.key_failed", cx);
            return;
        }
        let path = crate::preferences::Preferences::path();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let path = path.map_err(|_| "tools.key_failed")?;
                    let blob = turbodbn_services::password_protection::protect(id, &key)
                        .map_err(|_| "tools.key_failed")?;
                    crate::app_store::save(&path.with_file_name(file), namespace, &blob, 16384)
                        .map_err(|_| "tools.key_failed")
                })
                .await;
            let _ = cx.update(|cx| match result {
                Ok(()) => crate::feedback::success(t(cx, "tools.key_saved"), cx),
                Err(_) => failure("tools.key_failed", cx),
            });
        })
        .detach();
    }
    fn load_key(&self, signing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(path) = crate::preferences::Preferences::path() else {
            return;
        };
        let (file, namespace, id) = key_slot(signing);
        let field = if signing { &self.sign_key } else { &self.key }.clone();
        let before = field.read(cx).value();
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let blob = crate::app_store::load::<Vec<u8>>(
                        &path.with_file_name(file),
                        namespace,
                        16384,
                        |v| v.len() <= 16384,
                    )?;
                    if blob.is_empty() {
                        return Ok(String::new());
                    }
                    turbodbn_services::password_protection::unprotect(id, &blob)
                })
                .await;
            let _ = handle.update(cx, |_, window, cx| match result {
                Ok(value) => {
                    if field.read(cx).value() == before {
                        field.update(cx, |f, cx| f.set_value(value, window, cx));
                    }
                }
                Err(_) => failure("tools.key_failed", cx),
            });
        })
        .detach();
    }
}
impl EventEmitter<PanelEvent> for Tools {}
impl Focusable for Tools {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Panel for Tools {
    fn tab_key(&self, _: &App) -> Option<SharedString> {
        Some("utilities".into())
    }

    fn panel_name(&self) -> &'static str {
        "utilities"
    }
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::tabs::title("utilities", IconName::Settings2, t(cx, "tools.title"), cx)
    }
    fn zoomable(&self, _: &App) -> Option<gpui_component::dock::PanelControl> {
        None
    }
}
impl Tools {
    fn render_tool_editor(
        field: &Entity<InputState>,
        side: usize,
        label: &'static str,
        extra: impl IntoIterator<Item = AnyElement>,
        cx: &App,
    ) -> Div {
        let mut extra = extra.into_iter().peekable();
        let show_text_paste = side != 4 || extra.peek().is_none();
        let paste = field.clone();
        let copy = field.clone();
        let clear = field.clone();
        let has_text = !field.read(cx).value().is_empty();
        div()
            .v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .px_1()
            .pb_1()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .gap_1()
                    .h(px(32.))
                    .flex_shrink_0()
                    .child(div().truncate().font_semibold().child(t(cx, label)))
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .gap_1()
                            .children(extra)
                            .when(show_text_paste, |actions| {
                                actions.child(
                                    Button::new(("diff-paste-input", side))
                                        .small()
                                        .ghost()
                                        .label(t(cx, "tools.paste"))
                                        .on_click(move |_, window, cx| {
                                            if let Some(text) = cx
                                                .read_from_clipboard()
                                                .and_then(|item| item.text())
                                            {
                                                paste.update(cx, |input, cx| {
                                                    input.set_value(text, window, cx)
                                                });
                                            }
                                        }),
                                )
                            })
                            .child(
                                Button::new(("diff-copy-input", side))
                                    .small()
                                    .ghost()
                                    .icon(IconName::Copy)
                                    .tooltip(t(cx, "feedback.copy"))
                                    .disabled(!has_text)
                                    .on_click(move |_, _, cx| {
                                        let text = copy.read(cx).value().to_string();
                                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                                        crate::feedback::success(t(cx, "tools.copied"), cx);
                                    }),
                            )
                            .when(has_text, |actions| {
                                actions.child(
                                    Button::new(("diff-clear-input", side))
                                        .small()
                                        .ghost()
                                        .icon(IconName::CircleX)
                                        .tooltip(t(cx, "notes.clear_content"))
                                        .on_click(move |_, window, cx| {
                                            clear.update(cx, |input, cx| {
                                                input.set_value("", window, cx)
                                            });
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div().flex_1().min_h_0().w_full().child(
                    Input::new(field)
                        .size_full()
                        .font_family(cx.theme().mono_font_family.clone()),
                ),
            )
    }

    fn render_compare(&self, cx: &mut Context<Self>) -> Div {
        use gpui_component::resizable::{h_resizable, resizable_panel, v_resizable};

        let expanded = self.diff_expanded;
        let result = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .px_1()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .flex_wrap()
                    .gap_x_2()
                    .py_1()
                    .child(div().font_semibold().child(t(cx, "tools.diff_result")))
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .child(
                                Button::new("diff-inline")
                                    .small()
                                    .ghost()
                                    .selected(self.diff_inline)
                                    .label(t(cx, "tools.diff_inline"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_inline = !this.diff_inline;
                                        this.diff_list.splice(
                                            0..this.diff_list.item_count(),
                                            this.diff.len(),
                                        );
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("diff-copy")
                                    .small()
                                    .ghost()
                                    .icon(IconName::Copy)
                                    .tooltip(t(cx, "tools.copy"))
                                    .disabled(self.busy || self.diff_copy.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            this.diff_copy.clone(),
                                        ));
                                        crate::feedback::success(t(cx, "tools.copied"), cx);
                                    })),
                            )
                            .child(
                                Button::new("diff-expand")
                                    .small()
                                    .ghost()
                                    .icon(if expanded {
                                        IconName::Minimize
                                    } else {
                                        IconName::Maximize
                                    })
                                    .tooltip(t(
                                        cx,
                                        if expanded {
                                            "tools.diff_restore"
                                        } else {
                                            "tools.diff_expand"
                                        },
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_expanded = !this.diff_expanded;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .bg(cx.theme().background)
                    .when(
                        self.busy || !self.status.is_empty() || self.diff.is_empty(),
                        |pane| {
                            let message = if self.busy {
                                t(cx, "tools.diff_computing")
                            } else if self.status.is_empty() {
                                t(cx, "tools.diff_empty")
                            } else {
                                self.status.clone()
                            };
                            pane.child(
                                div()
                                    .h_flex()
                                    .gap_2()
                                    .p_3()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(message),
                            )
                        },
                    )
                    .when(
                        !self.busy && self.status.is_empty() && !self.diff.is_empty(),
                        |pane| {
                            pane.child(
                                gpui::list(
                                    self.diff_list.clone(),
                                    cx.processor(|this, index, _, cx| {
                                        this.render_diff_row(index, cx).into_any_element()
                                    }),
                                )
                                .size_full(),
                            )
                        },
                    ),
            );
        let body = div().v_flex().size_full().min_h_0().p_2();
        if expanded {
            return body.child(result);
        }
        let inputs = h_resizable(("diff-inputs", cx.entity_id()))
            .child(resizable_panel().child(Self::render_tool_editor(
                &self.input,
                0,
                "tools.diff_old",
                None,
                cx,
            )))
            .child(resizable_panel().child(Self::render_tool_editor(
                &self.right,
                1,
                "tools.diff_new",
                None,
                cx,
            )));
        body.child(
            v_resizable(("diff-tool", cx.entity_id()))
                .child(resizable_panel().child(inputs))
                .child(resizable_panel().child(result)),
        )
    }

    fn render_diff_row(&self, index: usize, cx: &App) -> Div {
        let line = &self.diff[index];
        let changed = line.changed;
        let cell = |old: bool| {
            let (number, text, spans, color, marker) = if old {
                (
                    line.left_number,
                    &line.left,
                    &line.left_spans,
                    cx.theme().danger,
                    "−",
                )
            } else {
                (
                    line.right_number,
                    &line.right,
                    &line.right_spans,
                    cx.theme().success,
                    "+",
                )
            };
            div()
                .h_flex()
                .items_start()
                .min_w_0()
                .min_h(px(22.))
                .when(changed && number.is_some(), |row| {
                    row.bg(color.opacity(0.13))
                })
                .child(
                    div()
                        .w(px(48.))
                        .flex_shrink_0()
                        .pr_2()
                        .text_right()
                        .text_color(cx.theme().muted_foreground)
                        .child(number.map(|value| value.to_string()).unwrap_or_default()),
                )
                .child(
                    div()
                        .w(px(16.))
                        .flex_shrink_0()
                        .text_color(color)
                        .when(changed && number.is_some(), |sign| sign.child(marker)),
                )
                .child(div().flex_1().min_w_0().pr_2().overflow_hidden().child(
                    StyledText::new(text.clone()).with_highlights(spans.iter().cloned().map(
                        |range| {
                            (
                                range,
                                HighlightStyle {
                                    background_color: Some(color.opacity(0.30)),
                                    ..Default::default()
                                },
                            )
                        },
                    )),
                ))
        };
        let row = div()
            .w_full()
            .font_family(cx.theme().mono_font_family.clone());
        if self.diff_inline {
            row.v_flex()
                .when(changed && line.left_number.is_some(), |row| {
                    row.child(cell(true))
                })
                .when(line.right_number.is_some(), |row| row.child(cell(false)))
        } else {
            row.flex().child(cell(true).flex_1()).child(
                cell(false)
                    .flex_1()
                    .border_l_1()
                    .border_color(cx.theme().border),
            )
        }
    }

    fn render_hash(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use engine::HashMode;
        use gpui_component::switch::Switch;

        let mode = match self.hash_mode {
            HashMode::Plain => "tools.hash_plain",
            HashMode::Hmac => "tools.hash_hmac",
            HashMode::AppendKey => "tools.hash_append",
        };
        div()
            .id("hash-tool")
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_3()
            .overflow_y_scroll()
            .child(
                tool_setting(t(cx, "tools.hash_mode"), cx).child(Self::setting_menu(
                    "hash-mode",
                    mode,
                    [
                        ("tools.hash_plain", HashMode::Plain),
                        ("tools.hash_hmac", HashMode::Hmac),
                        ("tools.hash_append", HashMode::AppendKey),
                    ],
                    |this, mode| this.hash_mode = mode,
                    cx,
                )),
            )
            .child(
                tool_setting(t(cx, "tools.hash_encoding"), cx).child(Self::setting_menu(
                    "hash-encoding",
                    if self.hash_base64 {
                        "tools.hash_base64"
                    } else {
                        "tools.hash_hex"
                    },
                    [("tools.hash_hex", false), ("tools.hash_base64", true)],
                    |this, base64| this.hash_base64 = base64,
                    cx,
                )),
            )
            .child(
                tool_setting(t(cx, "tools.hash_uppercase"), cx).child(
                    Switch::new("hash-uppercase")
                        .small()
                        .checked(self.hash_uppercase && !self.hash_base64)
                        .disabled(self.hash_base64)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.hash_uppercase = *checked;
                            this.schedule(cx);
                        })),
                ),
            )
            .when(self.hash_mode != HashMode::Plain, |body| {
                body.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(Input::new(&self.key).cleanable(true).w(px(240.)))
                        .child(
                            Button::new("save-tool-key")
                                .small()
                                .ghost()
                                .label(t(cx, "tools.remember_key"))
                                .on_click(cx.listener(|this, _, _, cx| this.save_key(false, cx))),
                        )
                        .child(
                            Button::new("load-tool-key")
                                .small()
                                .ghost()
                                .label(t(cx, "tools.load_key"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_key(false, window, cx)
                                })),
                        )
                        .child(
                            Button::new("tool-clear-saved-key")
                                .small()
                                .ghost()
                                .label(t(cx, "tools.clear_key"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_saved_key(false, window, cx)
                                })),
                        ),
                )
            })
            .child(
                div()
                    .h(px(132.))
                    .flex_shrink_0()
                    .child(Self::render_tool_editor(
                        &self.input,
                        2,
                        "tools.input",
                        None,
                        cx,
                    )),
            )
            .children(self.tool_status(cx))
            .children(
                engine::HASH_ALGORITHMS
                    .iter()
                    .enumerate()
                    .map(|(index, &name)| {
                        let digest = self.hashes.get(index).filter(|_| !self.busy);
                        div().v_flex().gap_1().flex_shrink_0().child(name).child(
                            div()
                                .h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .min_h(px(28.))
                                        .px_2()
                                        .py_1()
                                        .border_1()
                                        .border_color(cx.theme().border)
                                        .rounded_md()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .overflow_hidden()
                                        .child(digest.cloned().unwrap_or_default()),
                                )
                                .child(
                                    Button::new(("copy-digest", index))
                                        .small()
                                        .ghost()
                                        .icon(IconName::Copy)
                                        .tooltip(t(cx, "feedback.copy"))
                                        .disabled(digest.is_none())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if !this.busy
                                                && let Some(digest) = this.hashes.get(index)
                                            {
                                                copy_tool_text(digest.clone(), cx);
                                            }
                                        })),
                                ),
                        )
                    }),
            )
    }

    fn set_json_result(&mut self, text: String, preview: JsonPreview) {
        if self.json_output != text {
            self.json_folded.clear();
            self.json_selection = None;
            self.json_rows = (0..preview.lines.len()).collect();
            self.json_list.reset(self.json_rows.len());
        }
        self.json_output = text;
        self.json_preview = preview;
    }

    fn toggle_json_node(&mut self, index: usize, cx: &mut Context<Self>) {
        let Ok(row) = self.json_rows.binary_search(&index) else {
            return;
        };
        let Some(end) = self.json_preview.lines[index].end else {
            return;
        };
        self.json_selection = None;
        let start = row + 1;
        if self.json_folded.remove(&index) {
            let mut children = Vec::new();
            let mut line = index + 1;
            while line <= end {
                children.push(line);
                line = match self.json_preview.lines[line].end {
                    Some(end) if self.json_folded.contains(&line) => end + 1,
                    _ => line + 1,
                };
            }
            self.json_list.splice(row..start, children.len() + 1);
            self.json_rows.splice(start..start, children);
        } else {
            self.json_folded.insert(index);
            let stop = self.json_rows.partition_point(|&line| line <= end);
            self.json_list.splice(row..stop, 1);
            self.json_rows.drain(start..stop);
        }
        cx.notify();
    }

    fn json_node(&self, index: usize) -> Option<(Option<String>, String)> {
        let line = self.json_preview.lines.get(index)?;
        let text = line.text.trim_start();
        if text.starts_with(['}', ']']) {
            return None;
        }
        let mut key = None;
        let mut value = text;
        if text.starts_with('"') {
            let mut tokens = serde_json::Deserializer::from_str(text).into_iter::<String>();
            if tokens.next()?.is_err() {
                return None;
            }
            let end = tokens.byte_offset();
            if let Some(tail) = text[end..].trim_start().strip_prefix(':') {
                key = Some(text[..end].to_owned());
                value = tail.trim_start();
            }
        }
        let indent = line.text.len() - text.len();
        let mut value = value.trim_end_matches(',').to_owned();
        if let Some(end) = line.end {
            for child in &self.json_preview.lines[index + 1..=end] {
                value.push('\n');
                value.push_str(child.text.get(indent..).unwrap_or(&child.text));
            }
            if value.ends_with(',') {
                value.pop();
            }
        }
        Some((key, value))
    }

    fn json_line_text(&self, index: usize) -> String {
        let line = &self.json_preview.lines[index];
        let tabs = line.text.bytes().take_while(|&byte| byte == b'\t').count();
        let mut text = format!("{}{}", "    ".repeat(tabs), &line.text[tabs..]);
        if let Some(end) = line.end.filter(|_| self.json_folded.contains(&index)) {
            text.push_str(" … ");
            text.push_str(self.json_preview.lines[end].text.trim_start());
        }
        text
    }

    fn json_selection_on_line(&self, index: usize, len: usize) -> Range<usize> {
        let Some((a, b)) = self.json_selection else {
            return 0..0;
        };
        let (start, end) = (a.min(b), a.max(b));
        if index < start.0 || index > end.0 {
            return 0..0;
        }
        let from = if index == start.0 {
            start.1.min(len)
        } else {
            0
        };
        let to = if index == end.0 { end.1.min(len) } else { len };
        from..to
    }

    fn json_selected_text(&self) -> Option<String> {
        let (a, b) = self.json_selection?;
        if a == b {
            return None;
        }
        let (start, end) = (a.min(b), a.max(b));
        let from = self.json_rows.partition_point(|index| *index < start.0);
        let to = self.json_rows.partition_point(|index| *index <= end.0);
        Some(
            self.json_rows[from..to]
                .iter()
                .map(|&index| {
                    let text = self.json_line_text(index);
                    text[self.json_selection_on_line(index, text.len())].to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    fn render_json_line(&self, row: usize, cx: &Context<Self>) -> impl IntoElement {
        let index = self.json_rows[row];
        let line = &self.json_preview.lines[index];
        let folded = self.json_folded.contains(&index);
        let end_offset = line.offset + line.text.len();
        let first_style = self
            .json_preview
            .highlights
            .partition_point(|(range, _)| range.end <= line.offset);
        let styles = self.json_preview.highlights[first_style..]
            .iter()
            .take_while(|(range, _)| range.start < end_offset)
            .map(|(range, style)| {
                (
                    range.start.saturating_sub(line.offset)
                        ..range.end.min(end_offset) - line.offset,
                    *style,
                )
            });
        let tabs = line.text.bytes().take_while(|&byte| byte == b'\t').count();
        let content = self.json_line_text(index);
        let len = content.len();
        // Tab expansion changes byte offsets for the syntax highlight ranges.
        let added_indent = tabs * 3;
        let indent_bytes = line.text.len() - line.text.trim_start().len();
        let styles = styles.filter_map(|(range, style)| {
            (range.end > indent_bytes).then(|| {
                (
                    range.start.max(indent_bytes) + added_indent..range.end + added_indent,
                    style,
                )
            })
        });
        let selection = self.json_selection_on_line(index, len);
        let content: SharedString = content.into();
        let click_text = content.clone();
        let text = StyledText::new(content).with_highlights(combine_highlights(
            styles,
            [(
                selection,
                HighlightStyle {
                    background_color: Some(cx.theme().selection),
                    ..Default::default()
                },
            )],
        ));
        let layout = text.layout().clone();
        let drag_layout = layout.clone();
        let owner = cx.entity().downgrade();
        let row =
            div()
                .h_flex()
                .items_start()
                .min_h(px(22.))
                .font_family(cx.theme().mono_font_family.clone())
                .child(
                    div()
                        .w(px(48.))
                        .flex_shrink_0()
                        .pr_1()
                        .text_right()
                        .text_color(cx.theme().muted_foreground)
                        .child((index + 1).to_string()),
                )
                .child(div().w(px(22.)).h(px(22.)).flex_shrink_0().when(
                    line.end.is_some(),
                    |gutter| {
                        gutter.child(
                            Button::new(("json-fold", index))
                                .xsmall()
                                .ghost()
                                .icon(if folded {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .tooltip(t(
                                    cx,
                                    if folded {
                                        "tools.json_expand_node"
                                    } else {
                                        "tools.json_collapse_node"
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_json_node(index, cx)
                                })),
                        )
                    },
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .pr_2()
                        .id(("json-select-row", index))
                        .cursor(CursorStyle::IBeam)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                let byte = layout
                                    .index_for_position(event.position)
                                    .unwrap_or_else(|byte| byte)
                                    .min(len);
                                let point = (index, byte);
                                this.focus.focus(window);
                                this.json_selection = Some(if event.click_count == 2 {
                                    let span = json_double_click_range(&click_text, byte);
                                    ((index, span.start), (index, span.end))
                                } else {
                                    (point, point)
                                });
                                cx.notify();
                            }),
                        )
                        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                            if event.pressed_button != Some(MouseButton::Left) {
                                return;
                            }
                            if let Some((anchor, previous)) = this.json_selection {
                                let byte = drag_layout
                                    .index_for_position(event.position)
                                    .unwrap_or_else(|byte| byte)
                                    .min(len);
                                let point = (index, byte);
                                if point != previous {
                                    this.json_selection = Some((anchor, point));
                                    cx.notify();
                                }
                            }
                        }))
                        .child(text),
                );
        crate::context_menu::scoped(("json-row", index), row, move |mut menu, _, cx| {
            let Some(owner) = owner.upgrade() else {
                return menu;
            };
            let tools = owner.read(cx);
            if let Some(selected) = tools.json_selected_text() {
                menu = menu.item(
                    PopupMenuItem::new(t(cx, "tools.json_copy_selection"))
                        .on_click(move |_, _, cx| copy_tool_text(selected.clone(), cx)),
                );
            }
            if let Some((key, value)) = tools.json_node(index) {
                let is_container = value.starts_with(['{', '[']);
                if let Some(key) = key {
                    let node = format!("{{\n  {key}: {}\n}}", value.replace('\n', "\n  "));
                    menu = menu.item(
                        PopupMenuItem::new(t(cx, "tools.json_copy_member"))
                            .on_click(move |_, _, cx| copy_tool_text(node.clone(), cx)),
                    );
                } else if is_container {
                    let node = value.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t(cx, "tools.json_copy_member"))
                            .on_click(move |_, _, cx| copy_tool_text(node.clone(), cx)),
                    );
                }
                let value = serde_json::from_str::<String>(&value).unwrap_or(value);
                menu = menu.item(
                    PopupMenuItem::new(t(cx, "tools.json_copy_value"))
                        .on_click(move |_, _, cx| copy_tool_text(value.clone(), cx)),
                );
            }
            menu
        })
    }

    fn render_json(&self, cx: &mut Context<Self>) -> Div {
        use gpui_component::{
            resizable::{h_resizable, resizable_panel},
            switch::Switch,
        };

        let indentation = [
            ("tools.json_indent_2", "  "),
            ("tools.json_indent_4", "    "),
            ("tools.json_indent_tab", "\t"),
            ("tools.compact", ""),
        ];
        let current = indentation
            .iter()
            .find(|(_, value)| *value == self.json_indent)
            .map_or("tools.json_indent_4", |(label, _)| *label);
        let visible = self.json_output_visible;
        let toggle = || {
            Button::new("json-output-visibility")
                .small()
                .ghost()
                .icon(if visible {
                    IconName::PanelRightClose
                } else {
                    IconName::PanelRightOpen
                })
                .tooltip(t(
                    cx,
                    if visible {
                        "tools.json_hide_output"
                    } else {
                        "tools.json_show_output"
                    },
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.json_output_visible = !this.json_output_visible;
                    cx.notify();
                }))
        };
        let input = Self::render_tool_editor(
            &self.json_input,
            3,
            "tools.input",
            (!visible).then(|| toggle().into_any_element()),
            cx,
        );
        let result = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .px_1()
            .pb_1()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .h(px(32.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .truncate()
                            .font_semibold()
                            .child(t(cx, "tools.result")),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .child(toggle())
                            .child(
                                Button::new("json-select-output")
                                    .small()
                                    .ghost()
                                    .icon(IconName::File)
                                    .tooltip(t(cx, "tools.json_select_output"))
                                    .disabled(self.busy || self.json_output.is_empty())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        show_json_selection(this.json_output.clone(), window, cx);
                                    })),
                            )
                            .child(
                                Button::new("json-copy-output")
                                    .small()
                                    .ghost()
                                    .icon(IconName::Copy)
                                    .tooltip(t(cx, "tools.copy"))
                                    .disabled(
                                        self.busy
                                            || !self.status.is_empty()
                                            || self.json_output.is_empty(),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        copy_tool_text(this.json_output.clone(), cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div().flex_1().min_h_0().w_full().child(
                    div()
                        .size_full()
                        .id("json-result-preview")
                        .track_focus(&self.focus)
                        .key_context("Input")
                        .on_action(cx.listener(|this, _: &gpui_component::input::Copy, _, cx| {
                            if let Some(text) = this.json_selected_text() {
                                copy_tool_text(text, cx);
                            } else {
                                cx.propagate();
                            }
                        }))
                        .overflow_hidden()
                        .border_1()
                        .border_color(cx.theme().border)
                        .rounded_md()
                        .bg(cx.theme().background)
                        .child(
                            gpui::list(
                                self.json_list.clone(),
                                cx.processor(|this, row, _, cx| {
                                    this.render_json_line(row, cx).into_any_element()
                                }),
                            )
                            .size_full(),
                        ),
                ),
            );
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_3()
            .child(
                tool_setting(t(cx, "tools.json_indent"), cx).child(Self::setting_menu(
                    "json-indentation",
                    current,
                    indentation,
                    |this, indent| this.json_indent = indent,
                    cx,
                )),
            )
            .child(
                tool_setting(t(cx, "tools.json_sort"), cx).child(
                    Switch::new("json-sort")
                        .small()
                        .checked(self.json_sorted)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.json_sorted = *checked;
                            this.schedule(cx);
                        })),
                ),
            )
            .children(self.tool_status(cx))
            .child(div().flex_1().min_h_0().child(if visible {
                h_resizable(("json-tool", cx.entity_id()))
                    .child(resizable_panel().child(input))
                    .child(resizable_panel().child(result))
                    .into_any_element()
            } else {
                input.into_any_element()
            }))
    }

    fn setting_menu<T: Copy + 'static, const N: usize>(
        id: &'static str,
        current: &'static str,
        choices: [(&'static str, T); N],
        set: fn(&mut Self, T),
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        Button::new(id)
            .small()
            .label(t(cx, current))
            .dropdown_menu(move |mut menu, _, cx| {
                for (label, value) in choices {
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(t(cx, label)).on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            set(this, value);
                            this.schedule(cx);
                        });
                    }));
                }
                menu
            })
    }

    fn tool_status(&self, cx: &Context<Self>) -> Option<Div> {
        if self.busy {
            return Some(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t(cx, "tools.computing")),
            );
        }
        (!self.status.is_empty()).then(|| {
            div()
                .h_flex()
                .gap_2()
                .flex_wrap()
                .text_color(cx.theme().danger)
                .child(self.status.clone())
        })
    }

    fn render_cron_shortcuts(&self, cx: &Context<Self>) -> Div {
        let unix = self.option == "5";
        let year = self.option == "7";
        let pomelo = self.option == "pomelo";
        let examples = [
            (
                "tools.cron_every_five",
                if unix {
                    "*/5 * * * *"
                } else if pomelo {
                    "0 0/5 * * * *"
                } else if year {
                    "0 */5 * * * * *"
                } else {
                    "0 */5 * * * *"
                },
            ),
            (
                "tools.cron_daily",
                if unix {
                    "30 10 * * *"
                } else if year {
                    "0 30 10 * * * *"
                } else {
                    "0 30 10 * * *"
                },
            ),
            (
                "tools.cron_weekdays",
                if unix {
                    "0 9 * * 1-5"
                } else if pomelo {
                    "0 0 9 * * 1-5"
                } else if year {
                    "0 0 9 * * MON-FRI *"
                } else {
                    "0 0 9 * * MON-FRI"
                },
            ),
        ];
        let fields: [(&str, &[&str]); 7] = [
            (
                "tools.cron_second",
                if pomelo {
                    &["*", "0", "0/10", "30"]
                } else {
                    &["*", "0", "*/10", "30"]
                },
            ),
            (
                "tools.cron_minute",
                if pomelo {
                    &["*", "0", "0/5", "0/15", "30"]
                } else {
                    &["*", "0", "*/5", "*/15", "30"]
                },
            ),
            ("tools.cron_hour", &["*", "0", "9", "12", "18", "9-17"]),
            ("tools.cron_day", &["*", "1", "15", "1,15"]),
            ("tools.cron_month", &["*", "1", "1,7", "1-6"]),
            (
                "tools.cron_weekday",
                if unix || pomelo {
                    &["*", "0", "1-5", "0,6"]
                } else {
                    &["*", "SUN", "MON-FRI", "SAT,SUN"]
                },
            ),
            ("tools.cron_year", &["*"]),
        ];
        let start = usize::from(unix);
        let stop = if year { 7 } else { 6 };
        let current = self.input.read(cx).value();
        let values: Vec<_> = current.split_whitespace().collect();
        div()
            .v_flex()
            .gap_2()
            .when(pomelo, |group| group.child(t(cx, "tools.cron_pomelo_hint")))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_2()
                    .children(
                        examples
                            .into_iter()
                            .enumerate()
                            .map(|(id, (label, expression))| {
                                Button::new(("cron-example", id))
                                    .small()
                                    .outline()
                                    .label(t(cx, label))
                                    .tooltip(expression)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.input.update(cx, |input, cx| {
                                            input.set_value(expression, window, cx)
                                        });
                                    }))
                            }),
                    ),
            )
            .child(
                div().h_flex().flex_wrap().gap_2().children(
                    fields[start..stop]
                        .iter()
                        .enumerate()
                        .map(|(index, (label, choices))| {
                            let choices = *choices;
                            let owner = cx.entity().downgrade();
                            let count = stop - start;
                            div().v_flex().gap_1().child(t(cx, label)).child(
                                Button::new(("cron-field", index))
                                    .small()
                                    .label(values.get(index).copied().unwrap_or("*").to_owned())
                                    .dropdown_menu(move |mut menu, _, _| {
                                        for &value in choices {
                                            let owner = owner.clone();
                                            menu = menu.item(PopupMenuItem::new(value).on_click(
                                                move |_, window, cx| {
                                                    let _ = owner.update(cx, |this, cx| {
                                                        let current = this.input.read(cx).value();
                                                        let mut fields: Vec<_> =
                                                            current.split_whitespace().collect();
                                                        if fields.len() != count {
                                                            fields = vec!["*"; count];
                                                        }
                                                        fields[index] = value;
                                                        let expression = fields.join(" ");
                                                        this.input.update(cx, |input, cx| {
                                                            input.set_value(expression, window, cx)
                                                        });
                                                    });
                                                },
                                            ));
                                        }
                                        menu
                                    }),
                            )
                        }),
                ),
            )
    }

    fn render_content(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.kind {
            TEXT_TOOL => return self.text.clone().into_any_element(),
            PASSWORD_TOOL => return self.passwords.clone().into_any_element(),
            ID_TOOL => return self.ids.clone().into_any_element(),
            _ => {}
        }
        let options: Vec<&str> = match self.kind {
            2 => vec!["auto", "seconds", "milliseconds"],
            5 => vec!["5", "pomelo", "6", "7"],
            7 => vec![
                "generate",
                "decode",
                "qr-standard",
                "qr-wechat",
                "qr-douyin",
            ],
            _ => vec![],
        };
        match self.kind {
            0 => return self.render_compare(cx).into_any_element(),
            2 => {
                return div()
                    .size_full()
                    .child(self.time.clone())
                    .into_any_element();
            }
            3 => {
                return div()
                    .v_flex()
                    .size_full()
                    .min_h_0()
                    .child(
                        div().h_flex().px_3().pt_2().gap_2().children(
                            [(false, "tools.hash_digest"), (true, "tools.sign_tab")]
                                .into_iter()
                                .map(|(signing, label)| {
                                    Button::new(("hash-sign-mode", usize::from(signing)))
                                        .small()
                                        .ghost()
                                        .label(t(cx, label))
                                        .selected(self.signing == signing)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.signing = signing;
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
                    .child(div().flex_1().min_h_0().child(if self.signing {
                        self.render_signing(cx).into_any_element()
                    } else {
                        self.render_hash(cx).into_any_element()
                    }))
                    .into_any_element();
            }
            4 => return self.render_json(cx).into_any_element(),
            _ => {}
        }
        let copy = self.output.clone();
        let mut body = div().v_flex().size_full().min_h_0().gap_2().p_3();
        if self.kind == 8 {
            return body.child(self.http.clone()).into_any_element();
        }
        body = body.child(
            div()
                .h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("tool-copy")
                        .icon(IconName::Copy)
                        .label(t(cx, "tools.copy"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                copy.read(cx).value().to_string(),
                            ));
                            crate::feedback::success(t(cx, "tools.copied"), cx);
                        }),
                )
                .when(!options.is_empty(), |bar| {
                    bar.child(
                        Button::new("tool-options")
                            .label(option_label(&self.option, cx))
                            .dropdown_menu(move |mut menu, _, cx| {
                                for option in &options {
                                    let value = option.to_string();
                                    let owner = cx.try_global::<ToolHandle>().map(|g| g.0.clone());
                                    menu = menu.item(
                                        PopupMenuItem::new(option_label(option, cx)).on_click(
                                            move |_, _, cx| {
                                                if let Some(owner) = &owner {
                                                    owner.update(cx, |this, cx| {
                                                        this.option = value.clone();
                                                        if this.kind == 7
                                                            && this.option == "generate"
                                                        {
                                                            this.pasted_image = None;
                                                        }
                                                        this.schedule(cx);
                                                    });
                                                }
                                            },
                                        ),
                                    );
                                }
                                menu
                            }),
                    )
                })
                .child(
                    Button::new("tool-now")
                        .ghost()
                        .label(t(cx, "tools.run"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.schedule(cx))),
                ),
        );
        if matches!(self.kind, 6 | 7) {
            body = body.child(
                Button::new("save-tool-image")
                    .ghost()
                    .label(t(cx, "tools.save_image"))
                    .disabled(self.image_bytes.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.save_image(window, cx))),
            );
            body = body.child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(
                        Button::new("tool-image-file")
                            .label(t(cx, "tools.open_image"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.kind == 7 && this.option == "generate" {
                                    this.option = "decode".into();
                                }
                                this.import_image(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tool-copy-image")
                            .label(t(cx, "tools.copy_image"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(image) = &this.image {
                                    cx.write_to_clipboard(ClipboardItem::new_image(image));
                                }
                            })),
                    ),
            );
        }
        if self.kind == 1 {
            body = body.child(t(cx, "tools.jwt_unverified"));
        }
        if self.kind == 5 {
            body = body.child(t(cx, "tools.cron_hint")).child(
                Button::new("cron-timezone")
                    .label(if self.utc {
                        "UTC".into()
                    } else {
                        t(cx, "tools.local_time")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.utc = !this.utc;
                        this.schedule(cx);
                    })),
            );
        }
        if self.kind == 5 {
            body = body.child(self.render_cron_shortcuts(cx));
        }
        let paste = matches!(self.kind, 6 | 7).then(|| {
            Button::new("paste-tool-image")
                .small()
                .ghost()
                .label(t(cx, "tools.qr_paste"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.paste_clipboard(false, window, cx);
                }))
        });
        let clear_image = self.pasted_image.is_some().then(|| {
            Button::new("clear-clipboard-image")
                .small()
                .ghost()
                .icon(IconName::CircleX)
                .tooltip(t(cx, "notes.clear_content"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pasted_image = None;
                    this.schedule(cx);
                }))
        });
        let input = div()
            .h(px(if self.kind == 5 { 86. } else { 168. }))
            .flex_shrink_0()
            .child(Self::render_tool_editor(
                &self.input,
                4,
                if self.pasted_image.is_some() {
                    "tools.clipboard_image_loaded"
                } else {
                    "tools.input"
                },
                paste
                    .into_iter()
                    .chain(clear_image)
                    .map(IntoElement::into_any_element),
                cx,
            ));
        let output = div()
            .flex_1()
            .min_w_0()
            .h(px(240.))
            .child(Input::new(&self.output).disabled(true).size_full());
        let result = if let Some(image) = self.image.as_ref().filter(|_| !self.busy) {
            div().h_flex().items_start().gap_2().child(output).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(240.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        img(image.clone())
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            )
        } else {
            div().child(output)
        };
        body.child(input)
            .children(self.tool_status(cx))
            .child(t(
                cx,
                if self.kind == 7 && !self.busy {
                    match self.qr_format {
                        Some(engine::QrFormat::Standard) => "tools.qr_standard",
                        Some(engine::QrFormat::WeChat) => "tools.qr_wechat_payload",
                        _ => "tools.result",
                    }
                } else {
                    "tools.result"
                },
            ))
            .child(result)
            .id("tool-scroll")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .capture_action(
                cx.listener(|this, _: &gpui_component::input::Paste, window, cx| {
                    if matches!(this.kind, 6 | 7)
                        && this.input.read(cx).focus_handle(cx).is_focused(window)
                        && this.paste_clipboard(true, window, cx)
                    {
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let [path] = paths.paths() {
                    this.dropped_image(path.clone(), window, cx);
                }
            }))
            .into_any_element()
    }
}

pub struct ToolHandle(pub Entity<Tools>);
impl Global for ToolHandle {}

fn json_double_click_range(text: &str, byte: usize) -> Range<usize> {
    use gpui_component::{Rope, RopeExt as _};

    let mut quote = None;
    let mut escaped = false;
    for (offset, ch) in text.char_indices() {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                if (open..=offset).contains(&byte) {
                    return open + 1..offset;
                }
                quote = None;
            }
        } else if ch == '"' {
            quote = Some(offset);
        }
    }

    Rope::from_str(text).word_range(byte).unwrap_or(byte..byte)
}

fn show_json_selection(value: String, window: &mut Window, cx: &mut App) {
    let field = cx.new(|cx| InputState::new(window, cx).code_editor("json"));
    field.update(cx, |state, cx| state.set_value(value, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title(t(cx, "tools.json_select_output"))
            .w(px(760.))
            .child(Input::new(&field).disabled(true).w_full().h(px(360.)))
            .footer(|_, _, _, cx| {
                vec![
                    crate::feedback::actions()
                        .child(crate::feedback::close_button(cx))
                        .into_any_element(),
                ]
            })
    });
}

fn tool_setting(label: SharedString, cx: &App) -> Div {
    div()
        .h_flex()
        .justify_between()
        .gap_2()
        .min_h(px(36.))
        .px_2()
        .flex_shrink_0()
        .border_1()
        .border_color(cx.theme().border)
        .rounded_md()
        .child(label)
}

fn copy_tool_text(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    crate::feedback::success(t(cx, "tools.copied"), cx);
}

fn option_label(value: &str, cx: &App) -> SharedString {
    match value {
        "auto" => t(cx, "tools.auto"),
        "seconds" => t(cx, "tools.seconds"),
        "milliseconds" => t(cx, "tools.milliseconds"),
        "pretty" => t(cx, "tools.pretty"),
        "compact" => t(cx, "tools.compact"),
        "generate" => t(cx, "tools.generate"),
        "decode" => t(cx, "tools.qr_auto"),
        "qr-standard" => t(cx, "tools.qr_standard"),
        "qr-wechat" => t(cx, "tools.qr_wechat"),
        "qr-douyin" => t(cx, "tools.qr_douyin"),
        "5" => t(cx, "tools.cron5"),
        "pomelo" => t(cx, "tools.cron_pomelo"),
        "6" => t(cx, "tools.cron6"),
        "7" => t(cx, "tools.cron7"),
        _ => value.to_string().into(),
    }
}

fn tool_entries() -> impl Iterator<Item = (usize, &'static str)> {
    std::iter::once(TEXT_TOOL)
        .chain(0..TEXT_TOOL)
        .chain(PASSWORD_TOOL..=ID_TOOL)
        .map(|index| (index, KEYS[index]))
}

fn failure(key: &str, cx: &mut App) {
    let key = match key {
        "tools.key_failed" => "tools.key_failed",
        "tools.limit" => "tools.limit",
        _ => "tools.invalid",
    };
    let message = crate::locale::message(cx, key);
    crate::feedback::error(message, cx);
}

impl Render for Tools {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_content(window, cx)
    }
}
pub struct ToolDirectory {
    tools: Entity<Tools>,
    scroll: ScrollHandle,
}
impl ToolDirectory {
    pub fn new(tools: Entity<Tools>, cx: &mut Context<Self>) -> Self {
        cx.observe(&tools, |_, _, cx| cx.notify()).detach();
        Self {
            tools,
            scroll: ScrollHandle::new(),
        }
    }
}
impl Render for ToolDirectory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tools = self.tools.read(cx);
        let filter = tools.search.read(cx).value().to_lowercase();
        let selected = tools.kind;
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .p_2()
            .gap_2()
            .child(Input::new(&tools.search).cleanable(true))
            .child(
                div()
                    .id("tool-directory-scroll")
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .children(
                        tool_entries()
                            .filter(|(i, key)| {
                                t(cx, key).to_lowercase().contains(&filter)
                                    || [
                                        "compare diff 文档 文本",
                                        "jwt token 令牌",
                                        "timestamp date 时间 日期",
                                        "hash md5 sha 哈希",
                                        "json 格式化",
                                        "cron 定时",
                                        "base64 图片",
                                        "qr 二维码",
                                        "http api 接口 请求",
                                        "text url 字符串 文本 编码 解码 转义 命名 拆分 合并",
                                        "password random 密码 随机",
                                        "uuid objectid mongo 唯一编号",
                                    ][*i]
                                        .contains(&filter)
                            })
                            .map(|(i, key)| {
                                Button::new(("tool-card-menu", i))
                                    .ghost()
                                    .w_full()
                                    .h(px(34.))
                                    .justify_start()
                                    .icon(tool_icon(i))
                                    .label(t(cx, key))
                                    .when(i == selected, |b| {
                                        b.custom(
                                            gpui_component::button::ButtonCustomVariant::new(cx)
                                                .color(cx.theme().primary.opacity(0.14))
                                                .foreground(cx.theme().primary)
                                                .hover(cx.theme().primary.opacity(0.18))
                                                .active(cx.theme().primary.opacity(0.22)),
                                        )
                                    })
                                    .on_click(move |_, _, cx| {
                                        crate::tabs::layout(crate::tabs::LayoutAction::Tool(i), cx)
                                    })
                            }),
                    ),
            )
    }
}
pub fn status(cx: &App) -> SharedString {
    cx.try_global::<ToolHandle>()
        .map(|g| {
            let tools = g.0.read(cx);
            if tools.busy {
                t(cx, "tools.calculating")
            } else {
                t(cx, "tools.title")
            }
        })
        .unwrap_or_else(|| t(cx, "tools.title"))
}
