use super::LIMIT;
use serde::de::{MapAccess, Visitor};
#[derive(Clone)]
pub struct Parameter {
    pub name: String,
    pub kind: String,
    pub value: String,
}
fn invalid() -> String {
    "tools.sign_extract.invalid".into()
}
fn pair(name: String, kind: &str, value: String) -> Parameter {
    Parameter {
        name,
        kind: kind.into(),
        value,
    }
}
fn form(text: &str) -> Result<Vec<Parameter>, String> {
    text.split('&')
        .filter(|v| !v.is_empty())
        .map(|v| {
            let (k, v) = v.split_once('=').unwrap_or((v, ""));
            Ok(pair(
                super::url_decode(k, true)?,
                "string",
                super::url_decode(v, true)?,
            ))
        })
        .collect()
}
fn compact(text: &str) -> String {
    let mut out = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in text.chars() {
        if quoted {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            out.push(c);
        } else if !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}
struct Object;
impl<'de> Visitor<'de> for Object {
    type Value = Vec<Parameter>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a JSON object")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut rows = Vec::new();
        while let Some((name, value)) =
            map.next_entry::<String, Box<serde_json::value::RawValue>>()?
        {
            if rows.len() >= 512 {
                return Err(serde::de::Error::custom("limit"));
            }
            let raw = value.get();
            let (kind, value) = match raw.as_bytes().first() {
                Some(b'"') => (
                    "string",
                    serde_json::from_str::<String>(raw).map_err(serde::de::Error::custom)?,
                ),
                Some(b'{') | Some(b'[') => ("json", compact(raw)),
                Some(b't') | Some(b'f') => ("boolean", raw.into()),
                Some(b'n') => ("null", raw.into()),
                _ => ("number", raw.into()),
            };
            rows.push(pair(name, kind, value));
        }
        Ok(rows)
    }
}
pub fn extract(source: &str, text: &str) -> Result<Vec<Parameter>, String> {
    if text.len() > LIMIT {
        return Err("tools.limit".into());
    }
    let rows = match source {
        "URL" => {
            let (main, fragment) = text.trim().split_once('#').unwrap_or((text.trim(), ""));
            let mut rows = Vec::new();
            for part in [main, fragment] {
                if let Some((_, query)) = part.split_once('?') {
                    rows.extend(form(query)?);
                }
            }
            rows
        }
        "x-www-form-urlencoded" => {
            if text.contains(['\r', '\n']) || !text.contains('=') {
                return Err(invalid());
            }
            form(text.trim())?
        }
        "JSON" => {
            use serde::Deserializer;
            let mut de = serde_json::Deserializer::from_str(text);
            let rows = de.deserialize_map(Object).map_err(|_| invalid())?;
            de.end().map_err(|_| invalid())?;
            rows
        }
        "Form-data" if text.trim_start().starts_with("--") => multipart(text)?,
        "CSV" | "Form-data" => {
            if text.lines().all(|l| l.trim().is_empty() || l.contains('='))
                && !text.contains(',')
                && !text.contains('\t')
            {
                text.lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        let (k, v) = l.split_once('=').ok_or_else(invalid)?;
                        Ok(pair(k.trim().into(), "string", v.into()))
                    })
                    .collect::<Result<Vec<_>, String>>()?
            } else {
                let delimiter = if text.lines().next().is_some_and(|l| l.contains('\t')) {
                    b'\t'
                } else {
                    b','
                };
                let mut reader = csv::ReaderBuilder::new()
                    .has_headers(false)
                    .flexible(true)
                    .delimiter(delimiter)
                    .from_reader(text.as_bytes());
                let mut rows = Vec::new();
                for record in reader.records() {
                    let record = record.map_err(|_| invalid())?;
                    if !(2..=3).contains(&record.len()) || rows.len() >= 512 {
                        return Err(invalid());
                    }
                    rows.push(pair(
                        record[0].into(),
                        if record.len() == 3 {
                            &record[1]
                        } else {
                            "string"
                        },
                        record[record.len() - 1].into(),
                    ));
                }
                rows
            }
        }
        _ => return Err(invalid()),
    };
    if rows.len() > 512 || rows.iter().any(|p| p.name.is_empty() || p.kind.len() > 32) {
        return Err(invalid());
    }
    Ok(rows)
}
fn multipart(text: &str) -> Result<Vec<Parameter>, String> {
    let boundary = text
        .lines()
        .next()
        .ok_or_else(invalid)?
        .trim_end_matches('\r');
    if !boundary.is_ascii()
        || boundary.len() < 3
        || boundary.len() > 74
        || !text.trim_end().ends_with(&format!("{boundary}--"))
    {
        return Err(invalid());
    }
    let mut rows = Vec::new();
    let newline = if text.as_bytes().get(boundary.len()) == Some(&b'\r') {
        "\r\n"
    } else {
        "\n"
    };
    let delimiter = format!("{newline}{boundary}");
    for part in text
        .strip_prefix(boundary)
        .ok_or_else(invalid)?
        .split(&delimiter)
    {
        let part = part.strip_prefix(newline).unwrap_or(part);
        if part.starts_with("--") {
            break;
        }
        let (headers, body) = part
            .split_once("\r\n\r\n")
            .or_else(|| part.split_once("\n\n"))
            .ok_or_else(invalid)?;
        let header = headers
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-disposition:"))
            .ok_or_else(invalid)?;
        let mut name = None;
        let mut file = None;
        for field in header.split(';').skip(1) {
            let (k, v) = field.trim().split_once('=').ok_or_else(invalid)?;
            if v.len() < 2
                || !v.starts_with('"')
                || !v.ends_with('"')
                || v[1..v.len() - 1].contains('\\')
            {
                return Err(invalid());
            }
            if k.eq_ignore_ascii_case("name") {
                name = Some(v[1..v.len() - 1].to_owned());
            }
            if k.eq_ignore_ascii_case("filename") {
                file = Some(v[1..v.len() - 1].to_owned());
            }
        }
        let value = if let Some(file) = file.clone() {
            file
        } else {
            body.to_owned()
        };
        rows.push(pair(
            name.ok_or_else(invalid)?,
            if file.is_some() { "file" } else { "string" },
            value,
        ));
        if rows.len() > 512 {
            return Err(invalid());
        }
    }
    Ok(rows)
}
pub fn csv(rows: &[Parameter], two_columns: bool) -> Result<String, String> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    for p in rows {
        if two_columns {
            writer.write_record([&p.name, &p.value])
        } else {
            writer.write_record([&p.name, &p.kind, &p.value])
        }
        .map_err(|_| invalid())?;
    }
    String::from_utf8(writer.into_inner().map_err(|_| invalid())?).map_err(|_| invalid())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_retains_exact_numbers_and_nested_values() {
        let rows=extract("JSON",r#"{"n":900719925474099312345,"nested": { "n":900719925474099312345 },"n":"duplicate","empty":""}"#).unwrap();
        assert_eq!(rows[0].value, "900719925474099312345");
        assert_eq!(rows[1].value, r#"{"n":900719925474099312345}"#);
        assert_eq!(rows[2].name, "n");
        assert!(extract("JSON", "[]").is_err());
    }
    #[test]
    fn url_form_csv_roundtrip() {
        let rows = extract("URL", "https://example.test/?a=1&a=2&empty=#/page?b=x%2By").unwrap();
        assert_eq!(rows.len(), 4);
        let text = csv(&rows, false).unwrap();
        let restored = extract("CSV", &text).unwrap();
        assert_eq!(restored[3].value, "x+y");
        assert!(extract("x-www-form-urlencoded", "a=%zz").is_err());
    }
    #[test]
    fn multipart_delimiters_do_not_split_values_or_strip_real_newlines() {
        let text = "--owned\r\nContent-Disposition: form-data; name=\"x\"\r\n\r\ninline--owned-text\r\n\r\n--owned--\r\n";
        let rows = extract("Form-data", text).unwrap();
        assert_eq!(rows[0].value, "inline--owned-text\r\n");
    }
    #[test]
    fn multipart_files_remain_descriptors() {
        let text = "--owned\r\nContent-Disposition: form-data; name=\"x\"\r\n\r\na\r\n--owned\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"fixture.txt\"\r\n\r\nignored content\r\n--owned--\r\n";
        let rows = extract("Form-data", text).unwrap();
        assert_eq!(rows[1].kind, "file");
        assert_eq!(rows[1].value, "fixture.txt");
        assert!(
            extract(
                "Form-data",
                "--owned\r\nContent-Disposition: form-data; name=\"\r\n\r\na\r\n--owned--"
            )
            .is_err()
        );
    }
}

/// Rebuild an extracted source without changing parameter order or JSON scalar types.
pub fn sync_values(source: &str, original: &str, rows: &[Parameter]) -> Result<String, String> {
    let old = extract(source, original)?;
    if old.len() != rows.len() {
        return Err(invalid());
    }
    if source == "JSON" {
        let mut fields = Vec::new();
        for row in rows {
            let value = if row.kind == "string" {
                serde_json::to_string(&row.value).map_err(|_| invalid())?
            } else {
                let parsed: Box<serde_json::value::RawValue> =
                    serde_json::from_str(&row.value).map_err(|_| invalid())?;
                let check = extract("JSON", &format!("{{\"v\":{}}}", parsed.get()))?;
                if check[0].kind != row.kind {
                    return Err(invalid());
                }
                parsed.get().to_owned()
            };
            fields.push(format!(
                "{}: {}",
                serde_json::to_string(&row.name).map_err(|_| invalid())?,
                value
            ));
        }
        return Ok(format!("{{\n  {}\n}}", fields.join(",\n  ")));
    }
    if source == "URL" {
        let mut index = 0;
        let mut parts = Vec::new();
        for part in original.splitn(2, '#') {
            if let Some((prefix, query)) = part.split_once('?') {
                let count = form(query)?.len();
                let values = rows[index..index + count]
                    .iter()
                    .map(|row| {
                        format!(
                            "{}={}",
                            super::url_encode(&row.name),
                            super::url_encode(&row.value)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("&");
                parts.push(format!("{prefix}?{values}"));
                index += count;
            } else {
                parts.push(part.to_owned());
            }
        }
        return Ok(parts.join("#"));
    }
    Err(invalid())
}

#[cfg(test)]
mod sync_tests {
    #[test]
    fn edits_preserve_types_and_url_sections() {
        let original = r#"{"n":9007199254740993,"s":"old"}"#;
        let mut rows = super::extract("JSON", original).unwrap();
        rows[1].value = "new\nvalue".into();
        let synced = super::sync_values("JSON", original, &rows).unwrap();
        assert!(synced.contains("9007199254740993"));
        assert_eq!(
            super::extract("JSON", &synced).unwrap()[1].value,
            "new\nvalue"
        );
        rows[0].value = "invalid".into();
        assert!(super::sync_values("JSON", original, &rows).is_err());
        let url = "https://example.test/?a=1#/route?a=2&empty=";
        let mut rows = super::extract("URL", url).unwrap();
        rows[1].value = "a+b &中文".into();
        let synced = super::sync_values("URL", url, &rows).unwrap();
        assert!(synced.starts_with("https://example.test/?a=1#/route?"));
        assert_eq!(
            super::extract("URL", &synced).unwrap()[1].value,
            rows[1].value
        );
    }
}
