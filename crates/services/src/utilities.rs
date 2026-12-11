//! Bounded, local-only developer utilities. Inputs are never logged or persisted.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chrono::TimeZone;
use sha2::Digest;
use std::{io::Cursor, str::FromStr};
pub const LIMIT: usize = 1_048_576;
pub const KINDS: [&str; 8] = [
    "compare",
    "jwt",
    "timestamp",
    "hash",
    "json",
    "cron",
    "image",
    "qr",
];
mod circular_code;
pub mod crypto;
pub mod generate;
pub mod sign_parameters;
pub mod text;
mod wechat_code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrFormat {
    Standard,
    WeChat,
    Douyin,
}

pub struct Output {
    pub qr_format: Option<QrFormat>,
    pub text: String,
    pub image: Option<Vec<u8>>,
}
#[derive(Clone)]
pub struct DiffLine {
    pub changed: bool,
    pub left_number: Option<usize>,
    pub right_number: Option<usize>,
    pub left: String,
    pub right: String,
    pub left_spans: Vec<std::ops::Range<usize>>,
    pub right_spans: Vec<std::ops::Range<usize>>,
}
pub fn diff_lines(left: &str, right: &str) -> Result<Vec<DiffLine>, String> {
    if left.len() > LIMIT
        || right.len() > LIMIT
        || left.lines().count() + right.lines().count() > 20000
    {
        return Err("tools.limit".into());
    }
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_secs(2))
        .diff_lines(left, right);
    let mut lines = Vec::new();
    let mut deleted = Vec::new();
    let mut inserted = Vec::new();
    let flush = |deleted: &mut Vec<(usize, String)>,
                 inserted: &mut Vec<(usize, String)>,
                 lines: &mut Vec<DiffLine>| {
        for i in 0..deleted.len().max(inserted.len()) {
            let left = deleted.get(i);
            let right = inserted.get(i);
            let l = left.map(|(_, text)| text.clone()).unwrap_or_default();
            let r = right.map(|(_, text)| text.clone()).unwrap_or_default();
            let d = similar::TextDiff::configure()
                .timeout(std::time::Duration::from_millis(30))
                .diff_chars(&l, &r);
            let (mut lo, mut ro) = (0, 0);
            let (mut ls, mut rs) = (vec![], vec![]);
            for c in d.iter_all_changes() {
                let n = c.value().len();
                match c.tag() {
                    similar::ChangeTag::Delete => {
                        ls.push(lo..lo + n);
                        lo += n;
                    }
                    similar::ChangeTag::Insert => {
                        rs.push(ro..ro + n);
                        ro += n;
                    }
                    _ => {
                        lo += n;
                        ro += n;
                    }
                }
            }
            lines.push(DiffLine {
                changed: true,
                left_number: left.map(|(number, _)| *number),
                right_number: right.map(|(number, _)| *number),
                left: l,
                right: r,
                left_spans: ls,
                right_spans: rs,
            });
        }
        deleted.clear();
        inserted.clear();
    };
    for change in diff.iter_all_changes() {
        let text = change.value().trim_end_matches(['\r', '\n']).to_string();
        match change.tag() {
            similar::ChangeTag::Delete => {
                deleted.extend(change.old_index().map(|index| (index + 1, text)))
            }
            similar::ChangeTag::Insert => {
                inserted.extend(change.new_index().map(|index| (index + 1, text)))
            }
            _ => {
                flush(&mut deleted, &mut inserted, &mut lines);
                lines.push(DiffLine {
                    changed: false,
                    left_number: change.old_index().map(|index| index + 1),
                    right_number: change.new_index().map(|index| index + 1),
                    left: text.clone(),
                    right: text,
                    left_spans: vec![],
                    right_spans: vec![],
                });
            }
        }
    }
    flush(&mut deleted, &mut inserted, &mut lines);
    Ok(lines)
}
fn output(text: String) -> Output {
    Output {
        text,
        image: None,
        qr_format: None,
    }
}
fn fail() -> String {
    "tools.invalid".into()
}
pub fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
pub fn url_decode(text: &str, form: bool) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let pair = bytes.get(i + 1..i + 3).ok_or_else(fail)?;
                let n = std::str::from_utf8(pair)
                    .ok()
                    .and_then(|s| u8::from_str_radix(s, 16).ok())
                    .ok_or_else(fail)?;
                out.push(n);
                i += 3;
            }
            b'+' if form => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| fail())
}
pub fn selection(text: &str, mode: usize) -> Result<String, String> {
    if text.len() > LIMIT {
        return Err("tools.limit".into());
    }
    match mode {
        0 => serde_json::to_string(text).map_err(|_| fail()),
        1 => Ok(url_encode(text)),
        2 => url_decode(text, false),
        3 => url_decode(text, true),
        _ => Err(fail()),
    }
}
pub fn format(text: &str, url: bool) -> Result<String, String> {
    if text.len() > LIMIT {
        return Err("tools.limit".into());
    }
    if url {
        Ok(text.replace('?', "?\n").replace('&', "&\n"))
    } else {
        crate::database::sql_assist::format(Some(crate::DatabaseKind::MySql), text)
            .map_err(|_| fail())
    }
}
pub const HASH_ALGORITHMS: [&str; 4] = ["MD5", "SHA1", "SHA256", "SHA512"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HashMode {
    Plain,
    Hmac,
    AppendKey,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HashEncoding {
    Hex,
    UpperHex,
    Base64,
}

pub fn hash_text(
    algorithm: &str,
    input: &str,
    key: &str,
    mode: HashMode,
    encoding: HashEncoding,
) -> Result<String, String> {
    if input.len() > LIMIT || key.len() > 4096 {
        return Err("tools.limit".into());
    }
    macro_rules! digest {
        ($ty:ty) => {{
            let mut d = <$ty>::new();
            d.update(input.as_bytes());
            if mode == HashMode::AppendKey {
                d.update(key.as_bytes());
            }
            d.finalize().to_vec()
        }};
    }
    macro_rules! hmac {
        ($ty:ty) => {{
            use hmac::Mac;
            let mut d =
                <hmac::Hmac<$ty> as Mac>::new_from_slice(key.as_bytes()).map_err(|_| fail())?;
            d.update(input.as_bytes());
            d.finalize().into_bytes().to_vec()
        }};
    }
    let value = match (algorithm, mode == HashMode::Hmac) {
        ("MD5", false) => digest!(md5::Md5),
        ("SHA1", false) => digest!(sha1::Sha1),
        ("SHA256", false) => digest!(sha2::Sha256),
        ("SHA512", false) => digest!(sha2::Sha512),
        ("MD5", true) => hmac!(md5::Md5),
        ("SHA1", true) => hmac!(sha1::Sha1),
        ("SHA256", true) => hmac!(sha2::Sha256),
        ("SHA512", true) => hmac!(sha2::Sha512),
        _ => return Err(fail()),
    };
    Ok(match encoding {
        HashEncoding::Hex => value.iter().map(|byte| format!("{byte:02x}")).collect(),
        HashEncoding::UpperHex => value.iter().map(|byte| format!("{byte:02X}")).collect(),
        HashEncoding::Base64 => STANDARD.encode(value),
    })
}

pub fn format_json(input: &str, indent: &str, sorted: bool) -> Result<String, String> {
    use serde::Serialize;

    if input.len() > LIMIT {
        return Err("tools.limit".into());
    }
    let mut value: serde_json::Value = serde_json::from_str(input).map_err(|_| fail())?;
    if sorted {
        value.sort_all_objects();
    }
    if indent.is_empty() {
        return serde_json::to_string(&value).map_err(|_| fail());
    }
    let mut bytes = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
    value.serialize(&mut serializer).map_err(|_| fail())?;
    String::from_utf8(bytes).map_err(|_| fail())
}

pub const FORMATS: [&str; 8] = ["JSON", "SQL", "YAML", "XML", "HTML", "TOML", "INI", "Auto"];
pub fn detect_format(input: &str) -> Option<&'static str> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if serde_json::from_str::<serde_json::Value>(text).is_ok() {
        return Some("JSON");
    }
    if text.starts_with('<') {
        return Some(
            if text.to_ascii_lowercase().contains("<html")
                || text.to_ascii_lowercase().starts_with("<!doctype html")
            {
                "HTML"
            } else {
                "XML"
            },
        );
    }
    if [
        "SELECT ", "INSERT ", "UPDATE ", "DELETE ", "CREATE ", "WITH ",
    ]
    .iter()
    .any(|p| text.to_ascii_uppercase().starts_with(p))
    {
        return Some("SQL");
    }
    if toml::from_str::<toml::Value>(text).is_ok() {
        return Some("TOML");
    }
    if parse_ini(text).is_ok() {
        return Some("INI");
    }
    if serde_yaml::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_object() || v.is_array())
    {
        return Some("YAML");
    }
    None
}
fn parse_ini(text: &str) -> Result<serde_json::Value, String> {
    let mut root = serde_json::Map::new();
    let mut section = String::new();
    let mut count = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
            if section.is_empty() {
                return Err(fail());
            }
            root.entry(section.clone())
                .or_insert_with(|| serde_json::json!({}));
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(fail)?;
        let key = key.trim();
        if key.is_empty() {
            return Err(fail());
        }
        count += 1;
        let map = if section.is_empty() {
            &mut root
        } else {
            root.get_mut(&section)
                .and_then(|v| v.as_object_mut())
                .ok_or_else(fail)?
        };
        if map
            .insert(key.into(), serde_json::Value::String(value.trim().into()))
            .is_some()
        {
            return Err(fail());
        }
    }
    if count == 0 {
        return Err(fail());
    }
    Ok(serde_json::Value::Object(root))
}
pub fn convert_document(
    input: &str,
    source: &str,
    target: &str,
    indent: &str,
    order: i8,
) -> Result<String, String> {
    if input.len() > LIMIT {
        return Err("tools.limit".into());
    }
    let source = if source == "Auto" {
        detect_format(input).ok_or_else(fail)?
    } else {
        source
    };
    let target = if target == "Auto" { source } else { target };
    if ["SQL", "HTML", "XML"].contains(&source) {
        if source != target {
            return Err(fail());
        }
        return format_document(input, source, indent, order);
    }
    let value: serde_json::Value = match source {
        "JSON" => serde_json::from_str(input).map_err(|_| fail())?,
        "YAML" => serde_yaml::from_str(input).map_err(|_| fail())?,
        "TOML" => serde_json::to_value(toml::from_str::<toml::Value>(input).map_err(|_| fail())?)
            .map_err(|_| fail())?,
        "INI" => parse_ini(input)?,
        _ => return Err(fail()),
    };
    let json = serde_json::to_string(&value).map_err(|_| fail())?;
    let ordered = format_document(&json, "JSON", indent, order)?;
    let value: serde_json::Value = serde_json::from_str(&ordered).map_err(|_| fail())?;
    match target {
        "JSON" => Ok(ordered),
        "YAML" => serde_yaml::to_string(&value).map_err(|_| fail()),
        "TOML" => toml::to_string_pretty(&value).map_err(|_| fail()),
        "XML" => format_document(&ordered, "TOXML", indent, 0),
        "INI" => {
            fn scalar(v: &serde_json::Value) -> Result<String, String> {
                match v {
                    serde_json::Value::String(s) if !s.contains(['\r', '\n']) => Ok(s.clone()),
                    serde_json::Value::Number(_) | serde_json::Value::Bool(_) => Ok(v.to_string()),
                    _ => Err(fail()),
                }
            }
            let map = value.as_object().ok_or_else(fail)?;
            let mut out = String::new();
            for (k, v) in map {
                if !v.is_object() {
                    if k.contains(['=', '\n', '\r', '[', ']']) {
                        return Err(fail());
                    }
                    out.push_str(&format!("{k}={}\n", scalar(v)?));
                }
            }
            for (section, v) in map {
                if let Some(map) = v.as_object() {
                    if section.contains(['[', ']', '\r', '\n']) {
                        return Err(fail());
                    }
                    out.push_str(&format!("\n[{section}]\n"));
                    for (k, v) in map {
                        if k.contains(['=', '\r', '\n']) {
                            return Err(fail());
                        }
                        out.push_str(&format!("{k}={}\n", scalar(v)?));
                    }
                }
            }
            Ok(out)
        }
        _ => Err(fail()),
    }
}

pub fn format_document(input: &str, kind: &str, indent: &str, order: i8) -> Result<String, String> {
    if input.len() > LIMIT {
        return Err("tools.limit".into());
    }
    if kind == "SQL" {
        return format(input, false);
    }
    if kind == "XML" || kind == "HTML" {
        // Indenting mixed content or entity-reference events changes text values.
        // Preserve the original XML when meaningful text is present.
        if kind == "XML" {
            let document = roxmltree::Document::parse(input).map_err(|_| fail())?;
            if document
                .descendants()
                .any(|n| n.is_text() && n.text().is_some_and(|t| !t.trim().is_empty()))
            {
                return Ok(input.to_owned());
            }
        }
        let mut reader = quick_xml::Reader::from_str(input);
        let mut writer = quick_xml::Writer::new_with_indent(
            Vec::new(),
            if indent == "\t" { b'\t' } else { b' ' },
            indent.len().max(1),
        );
        loop {
            match reader.read_event().map_err(|_| fail())? {
                quick_xml::events::Event::Eof => break,
                event => writer.write_event(event).map_err(|_| fail())?,
            }
        }
        return String::from_utf8(writer.into_inner()).map_err(|_| fail());
    }
    let mut value: serde_json::Value = if kind == "YAML" {
        serde_yaml::from_str(input).map_err(|_| fail())?
    } else {
        serde_json::from_str(input).map_err(|_| fail())?
    };
    if kind == "TOXML" {
        fn node(name: &str, value: &serde_json::Value, out: &mut String) {
            out.push('<');
            out.push_str(name);
            out.push('>');
            match value {
                serde_json::Value::Object(map) => {
                    for (key, value) in map {
                        if key.chars().enumerate().all(|(i, c)| {
                            if i == 0 {
                                c.is_alphabetic() || c == '_'
                            } else {
                                c.is_alphanumeric() || c == '_' || c == '-' || c == '.'
                            }
                        }) && !key.is_empty()
                        {
                            node(key, value, out)
                        } else {
                            out.push_str("<entry><key>");
                            out.push_str(&html_escape::encode_text(key));
                            out.push_str("</key>");
                            node("value", value, out);
                            out.push_str("</entry>");
                        }
                    }
                }
                serde_json::Value::Array(values) => {
                    for value in values {
                        node("item", value, out)
                    }
                }
                serde_json::Value::Null => {}
                serde_json::Value::String(text) => out.push_str(&html_escape::encode_text(text)),
                other => out.push_str(&other.to_string()),
            }
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
        let mut xml = String::new();
        node("root", &value, &mut xml);
        return format_document(&xml, "XML", indent, 0);
    }
    fn sort(v: &mut serde_json::Value, order: i8) {
        match v {
            serde_json::Value::Object(map) => {
                for v in map.values_mut() {
                    sort(v, order)
                }
                if order != 0 {
                    let mut entries = std::mem::take(map).into_iter().collect::<Vec<_>>();
                    entries.sort_by(|a, b| {
                        if order > 0 {
                            a.0.cmp(&b.0)
                        } else {
                            b.0.cmp(&a.0)
                        }
                    });
                    map.extend(entries);
                }
            }
            serde_json::Value::Array(a) => {
                for v in a {
                    sort(v, order)
                }
            }
            _ => {}
        }
    }
    sort(&mut value, order);
    if kind == "YAML" {
        return serde_yaml::to_string(&value).map_err(|_| fail());
    }
    let text = serde_json::to_string(&value).map_err(|_| fail())?;
    format_json(&text, indent, false)
}

pub fn run(
    kind: &str,
    input: &str,
    right: &str,
    option: &str,
    key: &str,
) -> Result<Output, String> {
    if input.len() > LIMIT || right.len() > LIMIT || key.len() > 4096 {
        return Err("tools.limit".into());
    }
    match kind {
        "compare" => {
            if input.lines().count() + right.lines().count() > 20000 {
                return Err("tools.limit".into());
            }
            let diff = similar::TextDiff::configure()
                .timeout(std::time::Duration::from_secs(2))
                .diff_lines(input, right);
            let mut text = String::new();
            for change in diff.iter_all_changes() {
                text.push(match change.tag() {
                    similar::ChangeTag::Delete => '-',
                    similar::ChangeTag::Insert => '+',
                    _ => ' ',
                });
                text.push_str(change.value());
                if !change.value().ends_with('\n') {
                    text.push('\n');
                }
                if text.len() > LIMIT * 2 {
                    return Err("tools.limit".into());
                }
            }
            Ok(output(text))
        }
        "jwt" => {
            let parts = input.trim().split('.').collect::<Vec<_>>();
            if parts.len() != 3 {
                return Err(fail());
            }
            let decode = |s: &str| -> Result<serde_json::Value, String> {
                serde_json::from_slice(
                    &URL_SAFE_NO_PAD
                        .decode(s.trim_end_matches('='))
                        .map_err(|_| fail())?,
                )
                .map_err(|_| fail())
            };
            let payload = decode(parts[1])?;
            let dates = ["iat", "nbf", "exp"]
                .into_iter()
                .filter_map(|key| {
                    payload
                        .get(key)
                        .and_then(|v| v.as_i64())
                        .and_then(|n| chrono::DateTime::from_timestamp(n, 0))
                        .map(|date| (key, date.to_rfc3339()))
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            let value =
                serde_json::json!({"header":decode(parts[0])?,"payload":payload,"times_utc":dates});
            Ok(output(
                serde_json::to_string_pretty(&value).map_err(|_| fail())?,
            ))
        }
        "timestamp" => {
            let now = chrono::Utc::now();
            let date = if input.trim().is_empty() {
                now
            } else if let Ok(n) = input.trim().parse::<i64>() {
                if option == "seconds" || option == "auto" && n.unsigned_abs() < 100_000_000_000 {
                    chrono::DateTime::from_timestamp(n, 0)
                } else {
                    chrono::DateTime::from_timestamp_millis(n)
                }
                .ok_or_else(fail)?
            } else if let Ok(date) = chrono::DateTime::parse_from_rfc3339(input.trim()) {
                date.to_utc()
            } else {
                let date = chrono::NaiveDateTime::parse_from_str(input.trim(), "%Y-%m-%d %H:%M:%S")
                    .map_err(|_| fail())?;
                chrono::Local
                    .from_local_datetime(&date)
                    .single()
                    .ok_or_else(fail)?
                    .to_utc()
            };
            Ok(output(format!(
                "UTC: {}\nLocal: {}\nSeconds: {}\nMilliseconds: {}",
                date.to_rfc3339(),
                date.with_timezone(&chrono::Local).to_rfc3339(),
                date.timestamp(),
                date.timestamp_millis()
            )))
        }
        "hash" => {
            let (algorithm, suffix) = option.split_once(':').unwrap_or((option, ""));
            let mode = match suffix {
                "+key" => HashMode::AppendKey,
                "HMAC" => HashMode::Hmac,
                _ => HashMode::Plain,
            };
            Ok(output(hash_text(
                algorithm,
                input,
                key,
                mode,
                HashEncoding::Hex,
            )?))
        }
        "json" => Ok(output(format_json(
            input,
            if option == "compact" { "" } else { "  " },
            false,
        )?)),
        "cron" => {
            let mut fields = input
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let expected = match option {
                "5" => 5,
                "6" | "pomelo" => 6,
                "7" => 7,
                _ => return Err(fail()),
            };
            if fields.len() != expected {
                return Err(fail());
            }
            let unix = option == "5";
            if unix {
                fields.insert(0, "0".into());
            }
            if option == "pomelo"
                && fields.iter().any(|field| {
                    field != "*"
                        && field.split(',').any(|part| {
                            !part.as_bytes().first().is_some_and(u8::is_ascii_digit)
                                || !part.bytes().all(|byte| {
                                    byte.is_ascii_digit() || matches!(byte, b'-' | b'/')
                                })
                                || (part.contains('-') && part.contains('/'))
                        })
                })
            {
                return Err(fail());
            }
            if unix || option == "pomelo" {
                fields[5] = unix_weekdays(&fields[5], if unix { 7 } else { 6 })?;
            }
            let mut expressions = vec![fields.join(" ")];
            if unix && fields[3] != "*" && fields[5] != "*" {
                let mut a = fields.clone();
                a[3] = "*".into();
                let mut b = fields;
                b[5] = "*".into();
                expressions = vec![a.join(" "), b.join(" ")];
            }
            let mut times = Vec::new();
            for expression in expressions {
                let schedule = cron::Schedule::from_str(&expression).map_err(|_| fail())?;
                if right == "UTC" {
                    times.extend(
                        schedule
                            .upcoming(chrono::Utc)
                            .take(10)
                            .map(|t| t.to_rfc3339()),
                    );
                } else {
                    times.extend(
                        schedule
                            .upcoming(chrono::Local)
                            .take(10)
                            .map(|t| t.to_rfc3339()),
                    );
                }
            }
            times.sort();
            times.dedup();
            times.truncate(10);
            Ok(output(times.join("\n")))
        }
        "image" => {
            if input.trim().starts_with("https://") || input.trim().starts_with("http://") {
                return load_image_url(input.trim());
            }
            let data = input
                .trim()
                .split_once(',')
                .filter(|(h, _)| h.starts_with("data:image/") && h.ends_with(";base64"))
                .map_or(input.trim(), |(_, d)| d);
            let bytes = STANDARD
                .decode(
                    data.chars()
                        .filter(|c| !c.is_whitespace())
                        .collect::<String>(),
                )
                .map_err(|_| fail())?;
            image_output(&bytes)
        }
        "qr" => {
            // Automatic recognition treats ordinary text and web URLs as payloads.
            // Only positively identified image bytes enter the decoder.
            if option == "decode" && !input.trim().starts_with("data:image/") {
                let image = STANDARD
                    .decode(input.split_whitespace().collect::<String>())
                    .ok();
                if image
                    .as_ref()
                    .is_none_or(|bytes| image::guess_format(bytes).is_err())
                {
                    return run("qr", input, right, "generate", key);
                }
            }
            if option != "generate" {
                let invalid_image = || "tools.qr_image_invalid".to_owned();
                let data = input
                    .trim()
                    .split_once(',')
                    .map_or(input.trim(), |(_, data)| data);
                let bytes = STANDARD
                    .decode(data.split_whitespace().collect::<String>())
                    .map_err(|_| invalid_image())?;
                return decode_qr_image(&bytes, option);
            }
            let code = qrcode::QrCode::new(input.as_bytes()).map_err(|_| fail())?;
            let image = code
                .render::<image::Luma<u8>>()
                .min_dimensions(320, 320)
                .build();
            let mut bytes = Cursor::new(Vec::new());
            image
                .write_to(&mut bytes, image::ImageFormat::Png)
                .map_err(|_| fail())?;
            Ok(Output {
                text: input.into(),
                image: Some(bytes.into_inner()),
                qr_format: Some(QrFormat::Standard),
            })
        }
        _ => Err(fail()),
    }
}
fn unix_weekdays(field: &str, max: u8) -> Result<String, String> {
    if field == "*" || field.chars().any(|c| c.is_ascii_alphabetic()) {
        return Ok(field.into());
    }
    let mut days = std::collections::BTreeSet::new();
    for part in field.split(',') {
        let (base, step) = part.split_once('/').map_or((part, Ok(1u8)), |(b, s)| {
            (b, s.parse::<u8>().map_err(|_| fail()))
        });
        let step = step?;
        if step == 0 {
            return Err(fail());
        }
        let (start, end) = if base == "*" {
            (0, 6)
        } else if let Some((a, b)) = base.split_once('-') {
            (
                a.parse::<u8>().map_err(|_| fail())?,
                b.parse::<u8>().map_err(|_| fail())?,
            )
        } else {
            let d = base.parse::<u8>().map_err(|_| fail())?;
            (
                d,
                if max == 6 && part.contains('/') {
                    max
                } else {
                    d
                },
            )
        };
        if start > end || end > max {
            return Err(fail());
        }
        for day in (start..=end).step_by(step as usize) {
            days.insert(day % 7 + 1);
        }
    }
    Ok(days
        .into_iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join(","))
}
fn bounded_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| fail())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| fail())
}
fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut png = Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| fail())?;
    Ok(png.into_inner())
}

pub fn decode_qr_image(bytes: &[u8], option: &str) -> Result<Output, String> {
    let image = bounded_image(bytes).map_err(|_| "tools.qr_image_invalid".to_owned())?;
    let mut text = String::new();
    if matches!(option, "decode" | "qr-standard") {
        let mut prepared = rqrr::PreparedImage::prepare(image.to_luma8());
        text = prepared
            .detect_grids()
            .into_iter()
            .filter_map(|grid| grid.decode().ok().map(|(_, value)| value))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let format = if !text.is_empty() {
        Some(QrFormat::Standard)
    } else if option == "qr-standard" {
        None
    } else {
        let wanted = match option {
            "qr-wechat" => Some(QrFormat::WeChat),
            "qr-douyin" => Some(QrFormat::Douyin),
            _ => None,
        };
        circular_code::detect(&image, wanted).map(|(format, payload)| {
            text = payload.unwrap_or_default();
            format
        })
    };
    Ok(Output {
        text,
        image: Some(encode_png(&image)?),
        qr_format: format,
    })
}

fn load_image_url(address: &str) -> Result<Output, String> {
    use std::io::Read;
    let url = reqwest::Url::parse(address).map_err(|_| fail())?;
    if !url.username().is_empty() || url.password().is_some() || url.host_str().is_none() {
        return Err(fail());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| fail())?;
    let response = client
        .get(url)
        .send()
        .map_err(|_| "tools.image_download".to_string())?
        .error_for_status()
        .map_err(|_| "tools.image_download".to_string())?;
    const MAX: u64 = 16 * 1024 * 1024;
    if response.content_length().is_some_and(|n| n > MAX) {
        return Err("tools.limit".into());
    }
    let mut bytes = Vec::new();
    response
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "tools.image_download".to_string())?;
    if bytes.len() as u64 > MAX {
        return Err("tools.limit".into());
    }
    image_output(&bytes)
}

pub fn image_output(bytes: &[u8]) -> Result<Output, String> {
    let image = bounded_image(bytes)?;
    Ok(Output {
        text: format!("{} × {}", image.width(), image.height()),
        image: Some(encode_png(&image)?),
        qr_format: None,
    })
}
pub fn html_table(html: &str) -> Option<(String, bool)> {
    if html.len() > LIMIT {
        return None;
    }
    let document = scraper::Html::parse_fragment(html);
    let selector = |s| scraper::Selector::parse(s).ok();
    let table = document.select(&selector("table")?).next()?;
    let mut rows = Vec::new();
    let mut merged = false;
    for row in table.select(&selector("tr")?).take(1001) {
        let mut cells = Vec::new();
        for cell in row.select(&selector("th,td")?).take(257) {
            merged |= cell.value().attr("rowspan").is_some_and(|v| v != "1")
                || cell.value().attr("colspan").is_some_and(|v| v != "1");
            cells.push(
                cell.text()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('|', "\\|")
                    .replace(['\n', '\r'], " "),
            );
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    if rows.is_empty() || rows.len() > 1000 {
        return None;
    }
    let width = rows.iter().map(Vec::len).max()?;
    if width > 256 {
        return None;
    }
    let first_has_header = table
        .select(&selector("tr")?)
        .next()
        .is_some_and(|row| row.select(&selector("th").unwrap()).next().is_some());
    if !first_has_header {
        rows.insert(0, (1..=width).map(|n| n.to_string()).collect());
    }
    let mut out = String::new();
    for (i, row) in rows.iter_mut().enumerate() {
        row.resize(width, String::new());
        out.push_str(&format!("| {} |\n", row.join(" | ")));
        if i == 0 {
            out.push_str(&format!("| {} |\n", vec!["---"; width].join(" | ")));
        }
    }
    Some((out, merged))
}
pub fn base64_image(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaping_is_roundtrip() {
        let s = "a\n\"b\\c中文+";
        assert_eq!(
            serde_json::from_str::<String>(&selection(s, 0).unwrap()).unwrap(),
            s
        );
        assert_eq!(url_decode(&url_encode(s), false).unwrap(), s);
        assert_eq!(url_decode("a+b", false).unwrap(), "a+b");
        assert!(url_decode("%XZ", false).is_err());
    }
    #[test]
    fn hashes_and_tables() {
        assert_eq!(
            run("hash", "abc", "", "MD5", "").unwrap().text,
            "900150983cd24fb0d6963f7d28e17f72"
        );
        let (s, merged) = html_table(
            "<table><tr><th>A</th><th>B</th></tr><tr><td>a|b</td><td>&amp;</td></tr></table>",
        )
        .unwrap();
        assert!(s.contains("a\\|b"));
        assert!(s.contains("---"));
        assert!(!merged);
    }
    #[test]
    fn hash_modes_and_encodings_cover_all_algorithms() {
        for (algorithm, length) in HASH_ALGORITHMS.into_iter().zip([16, 20, 32, 64]) {
            for mode in [HashMode::Plain, HashMode::Hmac, HashMode::AppendKey] {
                let hex = hash_text(algorithm, "abc", "key", mode, HashEncoding::Hex).unwrap();
                let upper =
                    hash_text(algorithm, "abc", "key", mode, HashEncoding::UpperHex).unwrap();
                let encoded =
                    hash_text(algorithm, "abc", "key", mode, HashEncoding::Base64).unwrap();
                let bytes = STANDARD.decode(encoded).unwrap();
                assert_eq!(bytes.len(), length);
                assert_eq!(
                    hex,
                    bytes
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                assert_eq!(upper, hex.to_ascii_uppercase());
            }
        }
    }

    #[test]
    fn json_formats_with_custom_indent_and_sorts_nested_objects_only_when_enabled() {
        let input = r#"{"z":[{"b":1,"a":2}],"a":0}"#;
        assert_eq!(format_json(input, "", false).unwrap(), input);
        assert_eq!(
            format_json(input, "", true).unwrap(),
            r#"{"a":0,"z":[{"a":2,"b":1}]}"#
        );
        assert_eq!(
            format_json(r#"{"z":1,"a":2}"#, "\t", false).unwrap(),
            "{\n\t\"z\": 1,\n\t\"a\": 2\n}"
        );
    }
    #[test]
    fn json_jwt_timestamp_and_cron() {
        assert_eq!(
            run("json", " {\"x\": 1}", "", "compact", "").unwrap().text,
            "{\"x\":1}"
        );
        assert!(run("json", "{broken", "", "pretty", "").is_err());
        let jwt = format!(
            "{}.{}.fixture",
            URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#),
            URL_SAFE_NO_PAD.encode(br#"{"exp":0}"#)
        );
        let decoded = run("jwt", &jwt, "", "", "").unwrap().text;
        assert!(decoded.contains("1970-01-01"));
        assert!(
            run("timestamp", "0", "", "seconds", "")
                .unwrap()
                .text
                .contains("1970-01-01T00:00:00")
        );
        assert!(
            run("cron", "0 * * * *", "UTC", "5", "")
                .unwrap()
                .text
                .lines()
                .count()
                >= 10
        );
        assert!(run("cron", "0 * * * *", "UTC", "6", "").is_err());
        assert_eq!(
            run(
                "hash",
                "The quick brown fox jumps over the lazy dog",
                "",
                "SHA256:HMAC",
                "key"
            )
            .unwrap()
            .text,
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert!(
            html_table("<table><tr><td colspan='2'>x</td></tr></table>")
                .unwrap()
                .1
        );
    }
    #[test]
    fn unix_weekday_numbering_is_explicit() {
        assert_eq!(unix_weekdays("0,7", 7).unwrap(), "1");
        assert_eq!(unix_weekdays("1-5", 7).unwrap(), "2,3,4,5,6");
        assert_eq!(unix_weekdays("*/2", 7).unwrap(), "1,3,5,7");
        assert!(unix_weekdays("8", 7).is_err());
    }
    #[test]
    fn pomelo_uses_numeric_weekdays_and_explicit_step_origins() {
        use chrono::Datelike;

        let result = run("cron", "0 0/5 10 * * 0", "UTC", "pomelo", "").unwrap();
        assert_eq!(result.text.lines().count(), 10);
        assert!(result.text.lines().all(|line| {
            chrono::DateTime::parse_from_rfc3339(line)
                .unwrap()
                .weekday()
                == chrono::Weekday::Sun
        }));
        assert_eq!(unix_weekdays("1/2", 6).unwrap(), "2,4,6");
        assert!(run("cron", "0 0 10 * * 7", "UTC", "pomelo", "").is_err());
        assert!(run("cron", "0 */5 10 * * 0", "UTC", "pomelo", "").is_err());
    }
    #[test]
    fn inline_diff_keeps_unicode_offsets_and_aligned_lines() {
        let lines = diff_lines("中文 old\nunchanged", "中文 new\nunchanged").unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].left, "中文 old");
        assert_eq!(lines[0].right, "中文 new");
        assert!(
            lines[0]
                .left_spans
                .iter()
                .all(|r| lines[0].left.is_char_boundary(r.start)
                    && lines[0].left.is_char_boundary(r.end))
        );
        assert!(!lines[0].left_spans.is_empty());
        assert!(lines[1].left_spans.is_empty());
    }
    #[test]
    fn diff_keeps_source_numbers_for_missing_and_blank_lines() {
        let lines = diff_lines("keep\nremove\nanchor\nend", "keep\nanchor\n\nend").unwrap();
        let numbers: Vec<_> = lines
            .iter()
            .map(|line| (line.left_number, line.right_number, line.changed))
            .collect();
        assert_eq!(
            numbers,
            [
                (Some(1), Some(1), false),
                (Some(2), None, true),
                (Some(3), Some(2), false),
                (None, Some(3), true),
                (Some(4), Some(4), false),
            ]
        );
        assert!(lines[3].right.is_empty());
    }
    #[test]
    fn configuration_conversion_is_explicit_and_loss_checked() {
        assert_eq!(detect_format(r#"{"port":80}"#), Some("JSON"));
        let toml = convert_document(r#"{"server":{"port":80}}"#, "Auto", "TOML", "  ", 0).unwrap();
        let back = convert_document(&toml, "TOML", "JSON", "", 0).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&back).unwrap(),
            serde_json::json!({"server":{"port":80}})
        );
        let ini = convert_document(r#"{"server":{"port":80}}"#, "JSON", "INI", "  ", 0).unwrap();
        assert!(ini.contains("[server]"));
        assert!(convert_document(r#"{"rows":[1,2]}"#, "JSON", "INI", "  ", 0).is_err());
        assert!(convert_document("SELECT 1", "SQL", "XML", "  ", 0).is_err());
    }
    #[test]
    fn compact_json_and_xml_conversion() {
        let compact =
            format_document("{\n \"b\": [1,2], \"a\": \"text\"\n}", "JSON", "", 0).unwrap();
        assert!(!compact.contains('\n'));
        assert_eq!(compact, r#"{"b":[1,2],"a":"text"}"#);
        let xml = format_document(r#"{"a":"<&","bad name":[1,true]}"#, "TOXML", "  ", 0).unwrap();
        roxmltree::Document::parse(&xml).unwrap();
        let document = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(
            document
                .descendants()
                .find(|n| n.has_tag_name("a"))
                .unwrap()
                .text(),
            Some("<&")
        );
        assert!(xml.contains("<key>bad name</key>"));
    }
    #[test]
    fn document_formats_preserve_order_and_values() {
        let source = r#"{"b":2,"a":1,"rows":[3,1]}"#;
        let descending = format_document(source, "JSON", "  ", -1).unwrap();
        let value: serde_json::Value = serde_json::from_str(&descending).unwrap();
        assert_eq!(value["rows"], serde_json::json!([3, 1]));
        assert!(
            format_document(source, "YAML", "  ", 0)
                .unwrap()
                .contains("b: 2")
        );
        assert!(
            format_document("<root><a>1</a></root>", "XML", "  ", 0)
                .unwrap()
                .contains("<a>1</a>")
        );
    }
    #[test]
    fn automatic_qr_keeps_web_addresses_as_payload() {
        let address = "https://example.test/#/page?value=1";
        let generated = run("qr", address, "", "decode", "").unwrap();
        assert_eq!(
            decode_qr_image(&generated.image.unwrap(), "decode")
                .unwrap()
                .text,
            address
        );
    }
    #[test]
    fn qr_roundtrip() {
        let generated = run("qr", "local fixture", "", "generate", "").unwrap();
        let image = generated.image.unwrap();
        let decoded = run("qr", &STANDARD.encode(&image), "", "decode", "").unwrap();
        assert_eq!(decoded.image.as_deref(), Some(image.as_slice()));
        assert_eq!(decoded.text, "local fixture");
        assert_eq!(decoded.qr_format, Some(QrFormat::Standard));
        let wechat_only = run("qr", &STANDARD.encode(&image), "", "qr-wechat", "").unwrap();
        assert!(wechat_only.text.is_empty());
        assert!(wechat_only.qr_format.is_none());
        assert!(wechat_only.image.is_some());
    }

    #[test]
    fn qr_decodes_a_clipboard_bitmap_larger_than_the_text_limit() {
        let generated = run("qr", "clipboard fixture", "", "generate", "").unwrap();
        let qr = bounded_image(&generated.image.unwrap()).unwrap();
        let qr = qr
            .resize_exact(640, 640, image::imageops::FilterType::Nearest)
            .to_luma8();
        let mut dib = vec![0u8; 40];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&640i32.to_le_bytes());
        dib[8..12].copy_from_slice(&(-640i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        for pixel in qr.pixels() {
            dib.extend_from_slice(&[pixel[0]; 3]);
        }
        let bitmap = crate::note_images::dib_to_bmp(&dib).unwrap();
        assert!(bitmap.len() > LIMIT);
        let decoded = decode_qr_image(&bitmap, "decode").unwrap();
        assert_eq!(decoded.text, "clipboard fixture");
        assert_eq!(decoded.qr_format, Some(QrFormat::Standard));
        assert!(decoded.image.is_some());
    }
}
