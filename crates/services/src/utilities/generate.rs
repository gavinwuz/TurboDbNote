use rand::{Rng, seq::SliceRandom};
use std::collections::HashMap;

use super::{HashEncoding, HashMode, LIMIT, hash_text, url_decode};

pub const PASSWORD_GROUPS: [&[u8]; 4] = [
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    b"abcdefghijklmnopqrstuvwxyz",
    b"0123456789",
    b"!@#$%^&*()-_=+[]{}:,.?",
];

pub fn generate_passwords(
    length: usize,
    count: usize,
    enabled: [bool; 4],
    excluded_specials: &str,
) -> Result<String, &'static str> {
    let specials: Vec<_> = PASSWORD_GROUPS[3]
        .iter()
        .copied()
        .filter(|&byte| !excluded_specials.contains(char::from(byte)))
        .collect();
    if enabled[3] && specials.is_empty() {
        return Err("tools.password_no_specials");
    }
    let groups: Vec<_> = [
        PASSWORD_GROUPS[0],
        PASSWORD_GROUPS[1],
        PASSWORD_GROUPS[2],
        specials.as_slice(),
    ]
    .into_iter()
    .zip(enabled)
    .filter_map(|(group, enabled)| enabled.then_some(group))
    .collect();
    if groups.is_empty() || !(groups.len()..=256).contains(&length) || !(1..=100).contains(&count) {
        return Err("tools.password_range");
    }
    let pool: Vec<_> = groups
        .iter()
        .flat_map(|group| group.iter().copied())
        .collect();
    let mut rng = rand::rng();
    let mut result = Vec::with_capacity(count * (length + 1));
    for index in 0..count {
        if index > 0 {
            result.push(b'\n');
        }
        let start = result.len();
        for group in &groups {
            result.push(group[rng.random_range(0..group.len())]);
        }
        while result.len() - start < length {
            result.push(pool[rng.random_range(0..pool.len())]);
        }
        result[start..].shuffle(&mut rng);
    }
    String::from_utf8(result).map_err(|_| "tools.invalid")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IdFormat {
    Uuid,
    CompactUuid,
    ObjectId,
}

pub fn generate_ids(
    format: IdFormat,
    count: usize,
    uppercase: bool,
) -> Result<String, &'static str> {
    if !(1..=100).contains(&count) {
        return Err("tools.id_range");
    }
    Ok((0..count)
        .map(|_| {
            let mut value = match format {
                IdFormat::Uuid => uuid::Uuid::new_v4().hyphenated().to_string(),
                IdFormat::CompactUuid => uuid::Uuid::new_v4().simple().to_string(),
                IdFormat::ObjectId => bson::oid::ObjectId::new().to_hex(),
            };
            if uppercase && format != IdFormat::ObjectId {
                value.make_ascii_uppercase();
            }
            value
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

#[derive(Debug, PartialEq, Eq)]
pub enum SignError {
    InvalidRule,
    InvalidQuery,
    MissingParameter(String),
    AmbiguousParameter(String),
    MissingKey,
    Limit,
}

struct Parameters {
    names: Vec<String>,
    values: HashMap<String, Option<String>>,
}

fn parse_parameters(url: &str) -> Result<Parameters, SignError> {
    if url.len() > LIMIT {
        return Err(SignError::Limit);
    }
    let (main, fragment) = url.trim().split_once('#').unwrap_or((url.trim(), ""));
    let mut parameters = HashMap::<String, Option<String>>::new();
    let mut names = Vec::new();
    let mut entries = 0;
    for query in [main, fragment]
        .into_iter()
        .filter_map(|part| part.split_once('?').map(|(_, query)| query))
    {
        for entry in query.split('&').filter(|entry| !entry.is_empty()) {
            entries += 1;
            if entries > 512 {
                return Err(SignError::Limit);
            }
            let (name, value) = entry.split_once('=').unwrap_or((entry, ""));
            let name = url_decode(name, true).map_err(|_| SignError::InvalidQuery)?;
            let canonical = name.to_lowercase();
            if !parameters.contains_key(&canonical) {
                names.push(name);
            }
            let value = url_decode(value, true).map_err(|_| SignError::InvalidQuery)?;
            parameters
                .entry(canonical)
                .and_modify(|old| {
                    if old.as_ref() != Some(&value) {
                        *old = None;
                    }
                })
                .or_insert(Some(value));
        }
    }
    Ok(Parameters {
        names,
        values: parameters,
    })
}

pub fn parameter_names(url: &str) -> Result<Vec<String>, SignError> {
    Ok(parse_parameters(url)?
        .names
        .into_iter()
        .filter(|name| valid_parameter_name(name) && !name.eq_ignore_ascii_case("Sign"))
        .collect())
}

fn valid_parameter_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '[' | ']'))
}

#[derive(Debug, PartialEq, Eq)]
pub enum SignComparison {
    Match,
    Mismatch,
    Missing,
    Ambiguous,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Signature {
    pub digest: String,
    pub comparison: SignComparison,
}

pub fn sign_url(url: &str, rule: &str, key: &str) -> Result<Signature, SignError> {
    sign_parameters(parse_parameters(url)?.values, rule, key)
}

pub fn sign_fields(
    fields: impl IntoIterator<Item = (String, String)>,
    rule: &str,
    key: &str,
) -> Result<Signature, SignError> {
    let mut parameters = HashMap::<String, Option<String>>::new();
    for (name, value) in fields {
        parameters
            .entry(name.to_lowercase())
            .and_modify(|old| {
                if old.as_ref() != Some(&value) {
                    *old = None;
                }
            })
            .or_insert(Some(value));
    }
    sign_parameters(parameters, rule, key)
}

fn sign_parameters(
    parameters: HashMap<String, Option<String>>,
    rule: &str,
    key: &str,
) -> Result<Signature, SignError> {
    if rule.len() > 4096 || key.len() > 4096 {
        return Err(SignError::Limit);
    }
    let (algorithm, fields) = rule.trim().split_once('(').ok_or(SignError::InvalidRule)?;
    let algorithm = algorithm.trim().to_ascii_uppercase().replace('-', "");
    if !super::HASH_ALGORITHMS.contains(&algorithm.as_str()) {
        return Err(SignError::InvalidRule);
    }
    let fields = fields.strip_suffix(')').ok_or(SignError::InvalidRule)?;
    let mut parts = Vec::new();
    let (mut quoted, mut escaped, mut start) = (false, false, 0);
    for (index, ch) in fields.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
        } else if ch == '"' {
            quoted = true;
        } else if matches!(ch, '+' | ',') {
            parts.push(fields[start..index].trim());
            start = index + 1;
        }
    }
    if quoted {
        return Err(SignError::InvalidRule);
    }
    parts.push(fields[start..].trim());
    let fields = parts;
    if fields.len() > 100
        || fields.iter().any(|field| {
            !field.eq_ignore_ascii_case("{signKey}")
                && !valid_parameter_name(field)
                && serde_json::from_str::<String>(field).is_err()
        })
    {
        return Err(SignError::InvalidRule);
    }

    let mut text = String::new();
    for field in fields {
        let literal = serde_json::from_str::<String>(field).ok();
        let value = if let Some(literal) = &literal {
            literal.as_str()
        } else if field.eq_ignore_ascii_case("{signKey}") {
            if key.is_empty() {
                return Err(SignError::MissingKey);
            }
            key
        } else {
            parameters
                .get(&field.to_lowercase())
                .ok_or_else(|| SignError::MissingParameter(field.into()))?
                .as_deref()
                .ok_or_else(|| SignError::AmbiguousParameter(field.into()))?
        };
        if text.len() + value.len() > LIMIT {
            return Err(SignError::Limit);
        }
        text.push_str(value);
    }
    let digest = hash_text(&algorithm, &text, "", HashMode::Plain, HashEncoding::Hex)
        .map_err(|_| SignError::InvalidRule)?;
    let comparison = match parameters.get("sign") {
        None => SignComparison::Missing,
        Some(None) => SignComparison::Ambiguous,
        Some(Some(expected)) if expected.eq_ignore_ascii_case(&digest) => SignComparison::Match,
        Some(Some(_)) => SignComparison::Mismatch,
    };
    Ok(Signature { digest, comparison })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_cover_each_selected_group() {
        let generated = generate_passwords(12, 8, [true, false, true, true], "!@").unwrap();
        assert_eq!(generated.lines().count(), 8);
        for password in generated.lines() {
            assert_eq!(password.len(), 12);
            assert!(!password.contains(['!', '@']));
            assert!(password.bytes().all(|byte| !byte.is_ascii_lowercase()));
            for group in [0, 2, 3] {
                assert!(
                    password
                        .bytes()
                        .any(|byte| PASSWORD_GROUPS[group].contains(&byte))
                );
            }
        }
        assert!(generate_passwords(2, 1, [true; 4], "").is_err());
    }

    #[test]
    fn ids_use_the_requested_formats() {
        for (format, length) in [
            (IdFormat::Uuid, 36),
            (IdFormat::CompactUuid, 32),
            (IdFormat::ObjectId, 24),
        ] {
            let result = generate_ids(format, 10, true).unwrap();
            let ids: std::collections::HashSet<_> = result.lines().collect();
            assert_eq!(ids.len(), 10);
            assert!(ids.iter().all(|id| id.len() == length));
            if format != IdFormat::ObjectId {
                assert!(
                    ids.iter()
                        .all(|id| !id.bytes().any(|byte| byte.is_ascii_lowercase()))
                );
            }
        }
    }

    #[test]
    fn lists_parameters_in_source_order_and_compares_sign() {
        let url = "https://example.invalid/?B=2#/?A=1&Sign=C20AD4D76FE97759AA27A0C99BFF6710";
        assert_eq!(parameter_names(url).unwrap(), ["B", "A"]);
        assert_eq!(
            sign_url(url, "MD5(A+B)", "").unwrap().comparison,
            SignComparison::Match
        );
        assert_eq!(
            sign_url(url, "MD5(B+A)", "").unwrap().comparison,
            SignComparison::Mismatch
        );
    }

    #[test]
    fn signs_decoded_values_from_both_queries_in_rule_order() {
        let url =
            "https://example.invalid/game?GameType=2&userName=A%2BB#/?SERVERID=17&UserData=x+y";
        let digest = sign_url(
            url,
            "MD5(gameType + serverId + UserName + userdata + {signKey})",
            "fixture",
        )
        .unwrap();
        assert_eq!(
            digest.digest,
            hash_text(
                "MD5",
                "217A+Bx yfixture",
                "",
                HashMode::Plain,
                HashEncoding::Hex
            )
            .unwrap()
        );
        assert_eq!(
            sign_url(url, "MD5(ticket)", ""),
            Err(SignError::MissingParameter("ticket".into()))
        );
        assert_eq!(
            sign_url("https://example.invalid/?a=1#/?A=2", "MD5(a)", ""),
            Err(SignError::AmbiguousParameter("a".into()))
        );
        assert_eq!(
            sign_url(url, "MD5({signKey})", ""),
            Err(SignError::MissingKey)
        );
    }
}

#[cfg(test)]
mod literal_rule_tests {
    #[test]
    fn literals_keep_separators_and_unicode() {
        let signature = super::sign_url(
            "https://example.test/?a=x",
            r#"MD5(a+"中文+fixed,part")"#,
            "",
        )
        .unwrap();
        let expected = super::hash_text(
            "MD5",
            "x中文+fixed,part",
            "",
            super::HashMode::Plain,
            super::HashEncoding::Hex,
        )
        .unwrap();
        assert_eq!(signature.digest, expected);
        assert!(super::sign_url("https://example.test/?a=x", "MD5(a+\"unfinished)", "").is_err());
    }
}

#[cfg(test)]
mod exact_literal_regression {
    #[test]
    fn fields_accept_constant_with_and_without_key() {
        let fields = || {
            [
                ("platform_id", "112"),
                ("ActivityType", "35"),
                ("Ticket", "123"),
                ("Size", "20"),
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
        };
        for rule in [
            r#"MD5(platform_id+"get_awards"+ActivityType+Ticket+Size)"#,
            r#"MD5(platform_id+"get_awards"+ActivityType+Ticket+Size+{signKey})"#,
        ] {
            assert!(super::sign_fields(fields(), rule, "fixture-only").is_ok());
        }
    }
}
