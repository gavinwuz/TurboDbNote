use super::{LIMIT, url_decode, url_encode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Base64Encode,
    Base64Decode,
    HtmlEncode,
    HtmlDecode,
    UrlEncode,
    UrlDecode,
    FormEncode,
    FormDecode,
    Escape,
    Unescape,
    Join,
    Split,
    Sort,
    SortDescending,
    LastWord,
    LastWordDescending,
    Reverse,
    Shuffle,
    Deduplicate,
    RemoveEmpty,
    Sentence,
    Lower,
    Upper,
    Title,
    Camel,
    Pascal,
    Snake,
    Constant,
    Kebab,
    Cobol,
    Train,
    Alternate,
    Inverse,
}

impl Operation {
    pub fn apply(self, text: &str, separator: &str) -> Result<String, String> {
        use Operation::*;
        if text.len() > LIMIT || separator.len() > 256 {
            return Err("tools.limit".into());
        }
        let result = match self {
            Base64Encode => {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
            }
            Base64Decode => {
                use base64::Engine;
                String::from_utf8(
                    base64::engine::general_purpose::STANDARD
                        .decode(text.split_whitespace().collect::<String>())
                        .map_err(|_| "tools.invalid")?,
                )
                .map_err(|_| "tools.invalid")?
            }
            HtmlEncode => text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;"),
            HtmlDecode => html_escape::decode_html_entities(text).into_owned(),
            UrlEncode => url_encode(text),
            UrlDecode => url_decode(text, false)?,
            FormEncode => url_encode(text).replace("%20", "+"),
            FormDecode => url_decode(text, true)?,
            Escape => serde_json::to_string(text).map_err(|_| "tools.invalid")?,
            Unescape => {
                serde_json::from_str::<String>(text).map_err(|_| "tools.text_invalid_escape")?
            }
            Lower => text.to_lowercase(),
            Upper => text.to_uppercase(),
            Title | Sentence | Alternate | Inverse => change_case(self, text),
            Join | Split | Sort | SortDescending | LastWord | LastWordDescending | Reverse
            | Shuffle | Deduplicate | RemoveEmpty => self.lines(text, separator)?,
            _ => text
                .split('\n')
                .map(|line| name_case(self, line))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        if result.len() > LIMIT {
            return Err("tools.limit".into());
        }
        Ok(result)
    }

    fn lines(self, text: &str, separator: &str) -> Result<String, String> {
        use Operation::*;
        let separator = if separator == r"\t" { "\t" } else { separator };
        if self == Split {
            if separator.is_empty() {
                return Err("tools.text_missing_separator".into());
            }
            return Ok(text.replace(separator, "\n"));
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines: Vec<_> = normalized.split('\n').collect();
        match self {
            Join => {
                let size = lines.iter().map(|line| line.len()).sum::<usize>()
                    + separator.len() * lines.len().saturating_sub(1);
                if size > LIMIT {
                    return Err("tools.limit".into());
                }
                return Ok(lines.join(separator));
            }
            Sort => lines.sort(),
            SortDescending => lines.sort_by(|a, b| b.cmp(a)),
            LastWord => lines.sort_by(|a, b| last_word(a).cmp(last_word(b))),
            LastWordDescending => lines.sort_by(|a, b| last_word(b).cmp(last_word(a))),
            Reverse => lines.reverse(),
            Shuffle => {
                for end in (1..lines.len()).rev() {
                    let index = (uuid::Uuid::new_v4().as_u128() % (end as u128 + 1)) as usize;
                    lines.swap(index, end);
                }
            }
            Deduplicate => {
                let mut seen = std::collections::HashSet::new();
                lines.retain(|line| seen.insert(*line));
            }
            RemoveEmpty => lines.retain(|line| !line.trim().is_empty()),
            _ => unreachable!(),
        }
        Ok(lines.join("\n"))
    }
}

fn last_word(line: &str) -> &str {
    line.split_whitespace().next_back().unwrap_or_default()
}

fn change_case(operation: Operation, text: &str) -> String {
    let mut first = true;
    let mut alternate = operation == Operation::Inverse;
    let mut output = String::new();
    for ch in text.chars() {
        if ch.is_alphabetic() {
            let upper = match operation {
                Operation::Title | Operation::Sentence => std::mem::replace(&mut first, false),
                _ => {
                    let upper = alternate;
                    if ch.is_uppercase() || ch.is_lowercase() {
                        alternate = !alternate;
                    }
                    upper
                }
            };
            if upper {
                output.extend(ch.to_uppercase());
            } else {
                output.extend(ch.to_lowercase());
            }
        } else {
            output.push(ch);
            first |= operation == Operation::Title
                || matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | '\n');
        }
    }
    output
}

fn name_case(operation: Operation, text: &str) -> String {
    use Operation::*;
    let delimiter = match operation {
        Snake | Constant => "_",
        Kebab | Cobol | Train => "-",
        _ => "",
    };
    let mut output = String::new();
    let mut count = 0;
    let mut emit = |word: &str| {
        if count > 0 {
            output.push_str(delimiter);
        }
        if matches!(operation, Constant | Cobol) {
            output.push_str(&word.to_uppercase());
        } else if matches!(operation, Pascal | Train) || operation == Camel && count > 0 {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                output.extend(first.to_uppercase());
                output.push_str(&chars.as_str().to_lowercase());
            }
        } else {
            output.push_str(&word.to_lowercase());
        }
        count += 1;
    };
    for group in text
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let mut chars = group.char_indices().peekable();
        let mut start = 0;
        let mut previous: Option<char> = None;
        while let Some((index, ch)) = chars.next() {
            if ch.is_uppercase()
                && previous.is_some_and(|prev| {
                    prev.is_lowercase()
                        || prev.is_numeric()
                        || (prev.is_uppercase()
                            && chars.peek().is_some_and(|(_, next)| next.is_lowercase()))
                })
            {
                emit(&group[start..index]);
                start = index;
            }
            previous = Some(ch);
        }
        emit(&group[start..]);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::Operation;
    use super::Operation::*;

    #[test]
    fn codecs_preserve_unicode_and_reject_invalid_utf8() {
        let text = "中文 & < >\n";
        for (encode, decode) in [
            (Operation::Base64Encode, Operation::Base64Decode),
            (Operation::HtmlEncode, Operation::HtmlDecode),
        ] {
            assert_eq!(
                decode.apply(&encode.apply(text, "").unwrap(), "").unwrap(),
                text
            );
        }
        assert!(Operation::Base64Decode.apply("/w==", "").is_err());
    }
    #[test]
    fn distinguishes_form_decoding_and_roundtrips_json_escapes() {
        assert_eq!(UrlDecode.apply("a+b%2Bc", "").unwrap(), "a+b+c");
        assert_eq!(FormDecode.apply("a+b%2Bc", "").unwrap(), "a b+c");
        let text = "中文\n\\\"";
        let encoded = Escape.apply(text, "").unwrap();
        assert_eq!(Unescape.apply(&encoded, "").unwrap(), text);
    }

    #[test]
    fn handles_newlines_and_acronyms() {
        assert_eq!(Join.apply("a\r\nb\rc", ",").unwrap(), "a,b,c");
        assert_eq!(Split.apply("a\tb", r"\t").unwrap(), "a\nb");
        assert!(Split.apply("abc", "").is_err());
        assert_eq!(
            Snake.apply("HTTPServer 中文", "").unwrap(),
            "http_server_中文"
        );
        assert_eq!(Camel.apply("HTTPServer", "").unwrap(), "httpServer");
    }
}
