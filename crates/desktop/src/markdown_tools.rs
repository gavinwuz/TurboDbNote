use crate::{cell::CellView, locale::t};
use gpui::{prelude::*, *};
use gpui_component::{
    Disableable, Icon, IconName, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    input::RopeExt,
    menu::{DropdownMenu, PopupMenuItem},
};
use std::ops::Range;

actions!(markdown_tools, [Bold, Italic, Link]);
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(
            "ctrl-/",
            crate::cell::sql_range::ToggleComments,
            Some("NoteSql > Input"),
        ),
        KeyBinding::new("ctrl-b", Bold, Some("NoteMarkdown > Input")),
        KeyBinding::new("ctrl-i", Italic, Some("NoteMarkdown > Input")),
        KeyBinding::new("ctrl-k", Link, Some("NoteMarkdown > Input")),
    ]);
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Heading(u8),
    Bold,
    Italic,
    Strike,
    Code,
    Bullets,
    Numbers,
    Tasks,
    Link,
    Quote,
    CodeBlock,
    Table,
    Rule,
    Image,
}
pub(super) struct FormatMemo {
    format: Format,
    after: SharedString,
    caret: usize,
}
struct Edit {
    range: Range<usize>,
    text: String,
    caret: usize,
    select_ascii: usize,
}
fn byte_offset(source: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in source.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += ch.len_utf16();
    }
    source.len()
}
fn wrap(source: &str, range: Range<usize>, marker: &str) -> Edit {
    let selected = &source[range.clone()];
    let exact_before = source[..range.start].ends_with(marker)
        && !source
            .get(..range.start - marker.len())
            .is_some_and(|text| text.ends_with(&marker[..1]));
    let exact_after = source[range.end..].starts_with(marker)
        && !source
            .get(range.end + marker.len()..)
            .is_some_and(|text| text.starts_with(&marker[..1]));
    if exact_before && exact_after {
        let start = range.start - marker.len();
        return Edit {
            range: start..range.end + marker.len(),
            text: selected.into(),
            caret: start + selected.len(),
            select_ascii: 0,
        };
    }
    if selected.len() >= marker.len() * 2
        && selected.starts_with(marker)
        && selected.ends_with(marker)
    {
        let text = selected[marker.len()..selected.len() - marker.len()].to_string();
        let caret = range.start + text.len();
        return Edit {
            range,
            text,
            caret,
            select_ascii: 0,
        };
    }
    Edit {
        caret: range.start + marker.len() + selected.len(),
        range,
        text: format!("{marker}{selected}{marker}"),
        select_ascii: 0,
    }
}
fn list_body(line: &str) -> (&str, Option<Format>) {
    if let Some(text) = line
        .strip_prefix("- [ ] ")
        .or_else(|| line.strip_prefix("- [x] "))
    {
        return (text, Some(Format::Tasks));
    }
    for marker in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(marker) {
            return (text, Some(Format::Bullets));
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && line[digits..].starts_with(". ") {
        return (&line[digits + 2..], Some(Format::Numbers));
    }
    if let Some(text) = line.strip_prefix("> ") {
        return (text, Some(Format::Quote));
    }
    (line, None)
}
fn transform(source: &str, range: Range<usize>, format: Format) -> Edit {
    match format {
        Format::Bold => wrap(source, range, "**"),
        Format::Italic => wrap(source, range, "*"),
        Format::Strike => wrap(source, range, "~~"),
        Format::Code => {
            let text = &source[range.clone()];
            let length = text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0) + 1;
            let marker = "`".repeat(length);
            if text.starts_with('`') || text.ends_with('`') {
                Edit {
                    caret: range.start + marker.len() + 1 + text.len(),
                    range,
                    text: format!("{marker} {text} {marker}"),
                    select_ascii: 0,
                }
            } else {
                wrap(source, range, &marker)
            }
        }
        Format::Heading(_) | Format::Bullets | Format::Numbers | Format::Tasks | Format::Quote => {
            let start = source[..range.start].rfind('\n').map_or(0, |at| at + 1);
            let selected_end = if range.is_empty() {
                range.end
            } else {
                source[..range.end]
                    .char_indices()
                    .last()
                    .map_or(0, |(offset, _)| offset)
            };
            let end = source[selected_end..]
                .find('\n')
                .map_or(source.len(), |at| selected_end + at);
            let block = &source[start..end];
            let toggle = !matches!(format, Format::Heading(_))
                && block
                    .split('\n')
                    .all(|line| list_body(line.trim_end_matches('\r')).1 == Some(format));
            let text = block
                .split('\n')
                .enumerate()
                .map(|(index, line)| {
                    let cr = line.ends_with('\r');
                    let raw = line.trim_end_matches('\r');
                    let result = if let Format::Heading(level) = format {
                        let hashes = raw.bytes().take_while(|ch| *ch == b'#').count();
                        let body = if (1..=6).contains(&hashes) && raw[hashes..].starts_with(' ') {
                            &raw[hashes + 1..]
                        } else {
                            raw
                        };
                        if level == 0 {
                            body.to_string()
                        } else {
                            format!("{} {body}", "#".repeat(level as usize))
                        }
                    } else {
                        let body = list_body(raw).0;
                        if toggle {
                            body.to_string()
                        } else {
                            match format {
                                Format::Bullets => format!("- {body}"),
                                Format::Numbers => format!("{}. {body}", index + 1),
                                Format::Tasks => format!("- [ ] {body}"),
                                _ => format!("> {body}"),
                            }
                        }
                    };
                    format!("{result}{}", if cr { "\r" } else { "" })
                })
                .collect::<Vec<_>>()
                .join("\n");
            Edit {
                range: start..end,
                caret: start + text.len(),
                text,
                select_ascii: 0,
            }
        }
        Format::Link | Format::Image => {
            let selected = &source[range.clone()];
            let name = if selected.is_empty() {
                "text"
            } else {
                selected
            };
            let prefix = if format == Format::Image { "!" } else { "" };
            let name = name
                .replace('\\', "\\\\")
                .replace('[', "\\[")
                .replace(']', "\\]");
            let url = if format == Format::Image {
                "image-url"
            } else {
                "https://example.com"
            };
            let text = format!("{prefix}[{name}]({url})");
            Edit {
                caret: range.start + text.len() - url.len() - 1,
                range,
                text,
                select_ascii: url.len(),
            }
        }
        _ => {
            let selected = &source[range.clone()];
            let (text, inside) = match format {
                Format::CodeBlock => {
                    let size = selected
                        .split(|ch| ch != '`')
                        .map(str::len)
                        .max()
                        .unwrap_or(0)
                        .max(2)
                        + 1;
                    let fence = "`".repeat(size);
                    (format!("{fence}\n{selected}\n{fence}"), size + 1)
                }
                Format::Table => (
                    format!(
                        "| A | B |\n| --- | --- |\n| {} |  |",
                        selected
                            .replace('|', "\\|")
                            .replace("\r\n", "<br>")
                            .replace('\n', "<br>")
                    ),
                    2,
                ),
                _ => (
                    if selected.is_empty() {
                        "---".into()
                    } else {
                        format!("---\n{selected}")
                    },
                    3,
                ),
            };
            let leading = usize::from(range.start > 0 && !source[..range.start].ends_with('\n'));
            let trailing = range.end < source.len() && !source[range.end..].starts_with('\n');
            let replacement = format!(
                "{}{text}{}",
                if leading > 0 { "\n" } else { "" },
                if trailing { "\n" } else { "" }
            );
            Edit {
                caret: range.start + leading + inside,
                range,
                text: replacement,
                select_ascii: 0,
            }
        }
    }
}
fn excel_markdown(text: &str, heading: &str) -> Option<String> {
    if !text.contains('\t') || text.len() > 1024 * 1024 {
        return None;
    }
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let rows = reader.records().collect::<Result<Vec<_>, _>>().ok()?;
    let columns = rows.iter().map(|r| r.len()).max()?;
    if !(2..=128).contains(&columns) || rows.len() > 2000 {
        return None;
    }
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\\', "\\\\")
            .replace('|', "\\|")
            .replace("\r\n", "<br>")
            .replace(['\r', '\n'], "<br>")
    };
    let mut out = format!(
        "| {} |\n| {} |\n",
        (1..=columns)
            .map(|i| format!("{heading} {i}"))
            .collect::<Vec<_>>()
            .join(" | "),
        vec!["---"; columns].join(" | ")
    );
    for row in rows {
        out.push_str(&format!(
            "| {} |\n",
            (0..columns)
                .map(|i| escape(row.get(i).unwrap_or("")))
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    Some(out)
}
#[cfg(windows)]
pub(crate) fn clipboard_image_files() -> Vec<std::path::PathBuf> {
    use windows_sys::Win32::{
        System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        UI::Shell::DragQueryFileW,
    };
    // Read only explicit file-drop entries. Clipboard ownership remains with Windows.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return vec![];
        }
        let handle = GetClipboardData(15);
        let mut paths = vec![];
        if !handle.is_null() {
            let count = DragQueryFileW(handle, 0xffffffff, std::ptr::null_mut(), 0);
            if count <= 16 {
                for i in 0..count {
                    let len = DragQueryFileW(handle, i, std::ptr::null_mut(), 0);
                    if len > 32768 {
                        continue;
                    }
                    let mut buffer = vec![0u16; len as usize + 1];
                    DragQueryFileW(handle, i, buffer.as_mut_ptr(), len + 1);
                    paths.push(std::path::PathBuf::from(String::from_utf16_lossy(
                        &buffer[..len as usize],
                    )));
                }
            }
        }
        CloseClipboard();
        paths
    }
}
#[cfg(not(windows))]
pub(crate) fn clipboard_image_files() -> Vec<std::path::PathBuf> {
    vec![]
}
#[cfg(windows)]
pub(crate) fn clipboard_screenshot() -> Result<Option<Vec<u8>>, String> {
    use windows_sys::Win32::{
        Graphics::Gdi::{
            BITMAP, BITMAPINFO, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW, ReleaseDC,
        },
        System::{
            DataExchange::{
                CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
                RegisterClipboardFormatW,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
    };
    unsafe {
        let mut opened = false;
        for attempt in 0..3 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            if attempt < 2 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        if !opened {
            return Err("notes.image.clipboard_busy".into());
        }
        struct Close;
        impl Drop for Close {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }
        let _close = Close;
        let png_name = "PNG\0".encode_utf16().collect::<Vec<_>>();
        let png = RegisterClipboardFormatW(png_name.as_ptr());
        let mut invalid_dib = None;
        for format in [png, 17, 8] {
            if IsClipboardFormatAvailable(format) == 0 {
                continue;
            }
            let handle = GetClipboardData(format);
            if handle.is_null() {
                continue;
            }
            let size = GlobalSize(handle);
            if size == 0 || size > 160 * 1024 * 1024 {
                continue;
            }
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                continue;
            }
            let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
            GlobalUnlock(handle);
            if format == png {
                return Ok(Some(bytes));
            }
            match turbodbn_services::note_images::dib_to_bmp(&bytes) {
                Ok(bmp) => return Ok(Some(bmp)),
                Err(error) => invalid_dib = Some(error),
            }
        }
        if IsClipboardFormatAvailable(2) != 0 {
            let handle = GetClipboardData(2);
            if handle.is_null() {
                return Err("notes.image.invalid".into());
            }
            let mut bitmap: BITMAP = std::mem::zeroed();
            if GetObjectW(
                handle,
                std::mem::size_of::<BITMAP>() as i32,
                &mut bitmap as *mut _ as *mut _,
            ) == 0
            {
                return Err("notes.image.invalid".into());
            }
            let width = bitmap.bmWidth;
            let height = bitmap.bmHeight;
            if width <= 0 || height <= 0 || width as u64 * height as u64 > 40_000_000 {
                return Err("notes.image.invalid".into());
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = 40;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            let dc = GetDC(std::ptr::null_mut());
            if dc.is_null() {
                return Err("notes.image.invalid".into());
            }
            let lines = GetDIBits(
                dc,
                handle,
                0,
                height as u32,
                pixels.as_mut_ptr() as *mut _,
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(std::ptr::null_mut(), dc);
            if lines != height {
                return Err("notes.image.invalid".into());
            }
            let mut dib = Vec::with_capacity(40 + pixels.len());
            dib.extend_from_slice(std::slice::from_raw_parts(
                &info.bmiHeader as *const _ as *const u8,
                40,
            ));
            dib.extend(pixels);
            return turbodbn_services::note_images::dib_to_bmp(&dib).map(Some);
        }
        invalid_dib.map_or(Ok(None), Err)
    }
}
#[cfg(not(windows))]
pub(crate) fn clipboard_screenshot() -> Result<Option<Vec<u8>>, String> {
    Ok(None)
}
impl CellView {
    pub(super) fn paste_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.editing
            || self.batch_locked
            || !matches!(
                self.cell.content,
                turbodbn_core::CellContent::Markdown { .. }
            )
        {
            return false;
        }
        if let Some(html) = clipboard_html()
            && let Some((markdown, merged)) = turbodbn_services::utilities::html_table(&html)
        {
            self.editor.update(cx, |input, cx| {
                input.replace_text_in_range(None, &markdown, window, cx)
            });
            if merged {
                crate::feedback::notify(
                    gpui_component::notification::NotificationType::Warning,
                    t(cx, "tools.table_merged"),
                    cx,
                );
            }
            return true;
        }
        let files = clipboard_image_files();
        let screenshot = match clipboard_screenshot() {
            Ok(image) => image,
            Err(error) => {
                crate::feedback::error(crate::locale::message(cx, &error), cx);
                return true;
            }
        };
        let clipboard = cx.read_from_clipboard();
        let text = clipboard.as_ref().and_then(|c| c.text());
        if files.is_empty()
            && screenshot.is_none()
            && let Some(text) = text.as_ref()
            && !text.is_empty()
        {
            if let Some(markdown) = excel_markdown(text, t(cx, "dbwork.column.name").as_ref()) {
                self.editor.update(cx, |input, cx| {
                    input.replace_text_in_range(None, &markdown, window, cx)
                });
                return true;
            }
            return false;
        }
        let image = screenshot.or_else(|| {
            clipboard.as_ref().and_then(|c| {
                c.entries().iter().find_map(|e| {
                    if let gpui::ClipboardEntry::Image(image) = e {
                        Some(image.bytes.clone())
                    } else {
                        None
                    }
                })
            })
        });
        if files.is_empty() && image.is_none() {
            return false;
        }
        let editor = self.editor.clone();
        let before = editor.read(cx).value();
        let range = editor.update(cx, |input, cx| {
            input
                .selected_text_range(false, window, cx)
                .map(|s| s.range)
        });
        let path = self.note_path.clone();
        let id = self.cell.id;
        let work = cx.background_executor().spawn(async move {
            let mut payloads = vec![];
            if !files.is_empty() {
                if files.len() > 16 {
                    return Err("notes.image.invalid".to_string());
                }
                for file in files {
                    let size = std::fs::metadata(&file)
                        .map_err(|_| "notes.image.failed")?
                        .len();
                    if size > turbodbn_services::note_images::MAX_IMAGE_BYTES as u64 {
                        return Err("notes.image.invalid".into());
                    }
                    payloads.push(std::fs::read(file).map_err(|_| "notes.image.failed")?);
                }
            } else if let Some(bytes) = image {
                payloads.push(bytes);
            }
            let mut references = vec![];
            for bytes in payloads {
                let png = turbodbn_services::note_images::normalize_image(&bytes)?;
                references.push(turbodbn_services::note_images::store_png(&path, id, &png)?);
            }
            Ok::<_, String>(references)
        });
        cx.spawn_in(window, async move |owner, cx| {
            let result = work.await;
            let _ = owner.update_in(cx, |this, window, cx| match result {
                Ok(references) => {
                    if editor.read(cx).value() != before || !this.editing {
                        crate::feedback::error(t(cx, "notes.image.changed"), cx);
                        return;
                    }
                    let markdown = references
                        .iter()
                        .map(|p| format!("![{}]({p})", t(cx, "notes.image.title")))
                        .collect::<Vec<_>>()
                        .join("\n");
                    editor.update(cx, |input, cx| {
                        input.replace_text_in_range(range, &markdown, window, cx)
                    });
                }
                Err(error) => crate::feedback::error(crate::locale::message(cx, &error), cx),
            });
        })
        .detach();
        true
    }

    pub(super) fn markdown_format(
        &mut self,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editing
            || self.batch_locked
            || !matches!(
                self.cell.content,
                turbodbn_core::CellContent::Markdown { .. }
            )
        {
            return;
        }
        let toggle = matches!(
            format,
            Format::Bold
                | Format::Italic
                | Format::Strike
                | Format::Code
                | Format::Bullets
                | Format::Numbers
                | Format::Tasks
                | Format::Quote
        );
        if toggle
            && self.markdown_last.as_ref().is_some_and(|memo| {
                memo.format == format
                    && memo.after == self.editor.read(cx).value()
                    && memo.caret == self.editor.read(cx).cursor()
            })
        {
            self.markdown_last = None;
            let editor = self.editor.clone();
            window.defer(cx, move |window, cx| {
                editor.update(cx, |input, cx| input.focus(window, cx));
                window.dispatch_action(Box::new(gpui_component::input::Undo), cx);
            });
            return;
        }
        let count = self.editor.update(cx, |input, cx| {
            let source = input.value();
            let selection = input
                .selected_text_range(false, window, cx)
                .map(|selection| selection.range)
                .unwrap_or(0..0);
            let edit = transform(
                &source,
                byte_offset(&source, selection.start)..byte_offset(&source, selection.end),
                format,
            );
            let range = source[..edit.range.start].encode_utf16().count()
                ..source[..edit.range.end].encode_utf16().count();
            input.replace_text_in_range(Some(range), &edit.text, window, cx);
            let position = input.text().offset_to_position(edit.caret);
            input.set_cursor_position(position, window, cx);
            edit.select_ascii
        });
        self.markdown_last = Some(FormatMemo {
            format,
            after: self.editor.read(cx).value(),
            caret: self.editor.read(cx).cursor(),
        });
        let editor = self.editor.clone();
        window.defer(cx, move |window, cx| {
            editor.update(cx, |input, cx| input.focus(window, cx));
            for _ in 0..count {
                if let Ok(action) = cx.build_action("ui::SelectRight", None) {
                    window.dispatch_action(action, cx);
                }
            }
        });
    }
    pub(super) fn markdown_toolbar(&self, cx: &Context<Self>) -> Div {
        let owner = cx.entity().downgrade();
        let headings = owner.clone();
        let lists = owner;
        let mut bar = div().h_flex().flex_wrap().gap_1().items_center().child(
            Button::new("md-heading")
                .small()
                .ghost()
                .icon(IconName::CaseSensitive)
                .tooltip(t(cx, "md.heading"))
                .dropdown_caret(true)
                .disabled(self.batch_locked)
                .dropdown_menu(move |mut menu, _, cx| {
                    for (level, key) in [
                        (0, "md.paragraph"),
                        (1, "md.h1"),
                        (2, "md.h2"),
                        (3, "md.h3"),
                        (4, "md.h4"),
                        (5, "md.h5"),
                        (6, "md.h6"),
                    ] {
                        let owner = headings.clone();
                        menu = menu.item(PopupMenuItem::new(t(cx, key)).on_click(
                            move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.markdown_format(Format::Heading(level), window, cx)
                                });
                            },
                        ));
                    }
                    menu
                }),
        );
        for (format, key, path) in [
            (Format::Bold, "md.bold", "icons/md-bold.svg"),
            (Format::Italic, "md.italic", "icons/md-italic.svg"),
            (Format::Strike, "md.strike", "icons/md-strike.svg"),
            (Format::Code, "md.code", "icons/md-code.svg"),
        ] {
            bar = bar.child(
                Button::new(SharedString::from(key))
                    .small()
                    .ghost()
                    .icon(Icon::default().path(path))
                    .tooltip(t(cx, key))
                    .disabled(self.batch_locked)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.markdown_format(format, window, cx)
                    })),
            );
        }
        bar = bar.child(
            Button::new("md-list")
                .small()
                .ghost()
                .icon(Icon::default().path("icons/md-list.svg"))
                .tooltip(t(cx, "md.list"))
                .dropdown_caret(true)
                .disabled(self.batch_locked)
                .dropdown_menu(move |mut menu, _, cx| {
                    for (format, key) in [
                        (Format::Bullets, "md.bullets"),
                        (Format::Numbers, "md.numbers"),
                        (Format::Tasks, "md.tasks"),
                    ] {
                        let owner = lists.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t(cx, key))
                                .icon(IconName::Menu)
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.markdown_format(format, window, cx)
                                    });
                                }),
                        );
                    }
                    menu
                }),
        );
        for (format, key, path) in [
            (Format::Link, "md.link", "icons/md-link.svg"),
            (Format::Quote, "md.quote", "icons/md-quote.svg"),
            (
                Format::CodeBlock,
                "md.code_block",
                "icons/md-code-block.svg",
            ),
            (Format::Table, "md.table", "icons/md-table.svg"),
            (Format::Rule, "md.rule", "icons/md-rule.svg"),
            (Format::Image, "md.image", "icons/md-image.svg"),
        ] {
            bar = bar.child(
                Button::new(SharedString::from(key))
                    .small()
                    .ghost()
                    .icon(Icon::default().path(path))
                    .tooltip(t(cx, key))
                    .disabled(self.batch_locked)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.markdown_format(format, window, cx)
                    })),
            );
        }
        bar.child(
            Button::new("md-paste-image")
                .ghost()
                .small()
                .icon(Icon::default().path("icons/md-image.svg"))
                .tooltip(t(cx, "notes.image.paste"))
                .disabled(self.batch_locked)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.editor.update(cx, |input, cx| input.focus(window, cx));
                    if !this.paste_image(window, cx) {
                        crate::feedback::error(t(cx, "notes.image.clipboard_empty"), cx);
                    }
                })),
        )
    }
}
#[cfg(windows)]
fn clipboard_html() -> Option<String> {
    use windows_sys::Win32::System::{DataExchange::*, Memory::*};
    unsafe {
        let format =
            RegisterClipboardFormatW("HTML Format\0".encode_utf16().collect::<Vec<_>>().as_ptr());
        if IsClipboardFormatAvailable(format) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        struct Close;
        impl Drop for Close {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }
        let _close = Close;
        let handle = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle);
        if size > turbodbn_services::utilities::LIMIT || size == 0 {
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr as *const u8, size))
            .trim_end_matches('\0')
            .to_string();
        GlobalUnlock(handle);
        Some(text)
    }
}
#[cfg(not(windows))]
fn clipboard_html() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::{Edit, Format, byte_offset, transform};
    #[::core::prelude::v1::test]
    fn formatting_next_to_unicode_keeps_valid_boundaries() {
        for (source, range) in [
            ("中**标题**文", 5..11),
            ("😀*标题*文", 5..11),
            ("\r\n## 流程为：\r\n登录 → 选择区服角色", 0..0),
        ] {
            for format in [Format::Bold, Format::Italic, Format::Strike, Format::Code] {
                let edit = transform(source, range.clone(), format);
                assert!(source.is_char_boundary(edit.range.start));
                assert!(source.is_char_boundary(edit.range.end));
            }
        }
    }

    fn apply(source: &str, edit: Edit) -> String {
        format!(
            "{}{}{}",
            &source[..edit.range.start],
            edit.text,
            &source[edit.range.end..]
        )
    }
    #[test]
    fn shortcuts_match_only_markdown_input_descendants() {
        let predicate = gpui::KeyBindingContextPredicate::parse("NoteMarkdown > Input").unwrap();
        let markdown = [
            gpui::KeyContext::parse("NoteMarkdown").unwrap(),
            gpui::KeyContext::parse("Input").unwrap(),
        ];
        assert!(predicate.eval_inner(&markdown, &markdown));
        for other in ["Workspace", "NoteCell", "Settings"] {
            let contexts = [
                gpui::KeyContext::parse(other).unwrap(),
                gpui::KeyContext::parse("Input").unwrap(),
            ];
            assert!(!predicate.eval_inner(&contexts, &contexts));
        }
    }
    #[test]
    fn unicode_wrapping_and_toggle_preserve_content() {
        let source = "甲😀乙";
        assert_eq!(byte_offset(source, 3), 7);
        assert_eq!(
            apply(source, transform(source, 3..7, Format::Bold)),
            "甲**😀**乙"
        );
        assert_eq!(
            apply("**中文**", transform("**中文**", 2..8, Format::Bold)),
            "中文"
        );
        assert_eq!(
            apply("**中文**", transform("**中文**", 2..8, Format::Italic)),
            "***中文***"
        );
    }
    #[test]
    fn multiline_lists_preserve_crlf_and_exclude_next_line() {
        let source = "第一行\r\n第二行\r\n第三行";
        let end = source.find("第三行").unwrap();
        let formatted = apply(source, transform(source, 0..end, Format::Numbers));
        assert_eq!(formatted, "1. 第一行\r\n2. 第二行\r\n第三行");
        assert_eq!(
            apply("- a\n- b", transform("- a\n- b", 0..7, Format::Bullets)),
            "a\nb"
        );
    }
    #[test]
    fn inline_code_retains_edge_backticks_and_insertions_keep_selection() {
        let source = "`literal`";
        let formatted = apply(source, transform(source, 0..source.len(), Format::Code));
        assert!(markdown::to_html(&formatted).contains("<code>`literal`</code>"));
        assert!(apply("原文", transform("原文", 0..6, Format::Rule)).contains("原文"));
        assert!(apply("原文", transform("原文", 0..6, Format::Table)).contains("原文"));
        assert_eq!(
            apply("中文", transform("中文", 0..6, Format::Heading(1))),
            "# 中文"
        );
    }
    #[test]
    fn headings_replace_and_fences_keep_literal_backticks() {
        assert_eq!(
            apply("## 标题", transform("## 标题", 0..0, Format::Heading(1))),
            "# 标题"
        );
        let edit = transform("a```b", 0..5, Format::CodeBlock);
        assert_eq!(edit.text, "````\na```b\n````");
        let edit = transform("中文", 0..6, Format::Link);
        assert_eq!(
            &edit.text[edit.caret..edit.caret + edit.select_ascii],
            "https://example.com"
        );
    }
}

#[cfg(test)]
mod excel_paste_tests {
    #[test]
    fn tsv_preserves_first_row_empty_cells_and_markdown_escaping() {
        let source = "a\t\"b\nc\"\t\r\nx|y\t<z>\tlast\r\n";
        let result = super::excel_markdown(source, "列").unwrap();
        assert!(result.starts_with("| 列 1 | 列 2 | 列 3 |"));
        assert!(result.contains("| a | b<br>c |  |"));
        assert!(result.contains("x\\|y"));
        assert!(result.contains("&lt;z&gt;"));
        assert!(super::excel_markdown("normal, text", "列").is_none());
    }
}
