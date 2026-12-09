use super::*;
use serde::{Deserialize, Serialize};

pub(super) const SAVED_ID: u128 = 0xcde5f204bf234d74933e890d2404c1c8;
pub(super) const ENV_ID: u128 = 0xfc925635ffda4429ba19ccc4d16482df;
const SIGN_ID: u128 = 0x7d9bdcc482184943b834325b908884d1;
const LIMIT: usize = 8 * 1024 * 1024;

pub(super) fn save_encrypted<T: Serialize>(name: &str, id: u128, value: &T) -> Result<(), String> {
    let path = crate::preferences::Preferences::path().map_err(|_| "tools.key_failed")?;
    let text = serde_json::to_string(value).map_err(|_| "tools.key_failed")?;
    let bytes =
        turbodbn_services::password_protection::protect_document(uuid::Uuid::from_u128(id), &text)
            .map_err(|_| "tools.http.store_encrypt")?;
    crate::app_store::save(
        &path.with_file_name(format!("{name}.json")),
        name,
        &bytes,
        LIMIT,
    )
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct SigningLibrary {
    keys: Vec<(String, String)>,
    rules: Vec<(String, String)>,
}

pub(crate) fn select_signing_key(field: Entity<InputState>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            let library = cx
                .background_executor()
                .spawn(async { load_encrypted::<SigningLibrary>("http-signing", SIGN_ID) })
                .await;
            let _ = cx.update(|window, cx| {
                let Ok(library) = library else {
                    crate::feedback::error(t(cx, "tools.key_failed"), cx);
                    return;
                };
                let remark = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(t(cx, "tools.http.key_remark"))
                });
                let key = cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(true)
                        .placeholder(t(cx, "tools.remember_key"))
                });
                window.open_dialog(cx, move |dialog, _, cx| {
                    let (field, remark, key) = (field.clone(), remark.clone(), key.clone());
                    let view_field = field.clone();
                    let items = library.keys.clone();
                    dialog
                        .title(t(cx, "tools.http.sign_keys"))
                        .child(
                            div()
                                .id("stored-signing-keys")
                                .v_flex()
                                .max_h(px(230.))
                                .overflow_y_scroll()
                                .children(items.into_iter().enumerate().map(
                                    |(index, (name, value))| {
                                        let field = view_field.clone();
                                        let delete_name = name.clone();
                                        div()
                                            .h_flex()
                                            .gap_2()
                                            .child(
                                                Button::new(("signing-key-choice", index))
                                                    .ghost()
                                                    .flex_1()
                                                    .label(name)
                                                    .on_click(move |_, window, cx| {
                                                        field.update(cx, |input, cx| {
                                                            input.set_value(
                                                                value.clone(),
                                                                window,
                                                                cx,
                                                            )
                                                        });
                                                        window.close_dialog(cx);
                                                    }),
                                            )
                                            .child(
                                                Button::new(("remove-signing-key-choice", index))
                                                    .ghost()
                                                    .icon(IconName::Delete)
                                                    .tooltip(t(cx, "tools.clear_key"))
                                                    .on_click(move |_, window, cx| {
                                                        let name = delete_name.clone();
                                                        crate::feedback::confirm(
                                                            t(cx, "tools.clear_key"),
                                                            t(cx, "tools.clear_key_confirm"),
                                                            window,
                                                            cx,
                                                            move |window, cx| {
                                                                persist_signing(
                                                                    SigningEdit::DeleteKey(
                                                                        name.clone(),
                                                                    ),
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        );
                                                    }),
                                            )
                                    },
                                )),
                        )
                        .child(Input::new(&remark).cleanable(true))
                        .child(Input::new(&key).cleanable(true))
                        .footer(move |_, _, _, cx| {
                            let (field, remark, key) = (field.clone(), remark.clone(), key.clone());
                            vec![
                                crate::feedback::footer_actions()
                                    .child(crate::feedback::close_button(cx))
                                    .child(
                                        Button::new("save-named-signing-key")
                                            .primary()
                                            .label(t(cx, "tools.http.save"))
                                            .on_click(move |_, window, cx| {
                                                let name =
                                                    remark.read(cx).value().trim().to_owned();
                                                let value = key.read(cx).value();
                                                if name.is_empty()
                                                    || name.len() > 128
                                                    || value.is_empty()
                                                    || value.len() > 4096
                                                {
                                                    crate::feedback::error(
                                                        t(cx, "tools.http.invalid"),
                                                        cx,
                                                    );
                                                    return;
                                                }
                                                field.update(cx, |input, cx| {
                                                    input.set_value(value.clone(), window, cx)
                                                });
                                                persist_signing(
                                                    SigningEdit::Key(name, value.to_string()),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    )
                                    .into_any_element(),
                            ]
                        })
                });
            });
        })
        .detach();
}

enum SigningEdit {
    Key(String, String),
    DeleteKey(String),
    Rule(String, String),
}
static SIGNING_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn persist_signing(edit: SigningEdit, window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
    cx.spawn(async move |cx| {
        let saved = cx
            .background_executor()
            .spawn(async move {
                let _guard = SIGNING_WRITE.lock().map_err(|_| "tools.key_failed")?;
                let mut library = load_encrypted::<SigningLibrary>("http-signing", SIGN_ID)?;
                let (list, name, value) = match edit {
                    SigningEdit::Key(name, value) => (&mut library.keys, name, Some(value)),
                    SigningEdit::DeleteKey(name) => (&mut library.keys, name, None),
                    SigningEdit::Rule(name, value) => (&mut library.rules, name, Some(value)),
                };
                list.retain(|(entry, _)| entry != &name);
                if let Some(value) = value {
                    list.insert(0, (name, value));
                }
                if list.len() > 64 {
                    return Err("tools.limit".into());
                }
                save_encrypted("http-signing", SIGN_ID, &library)
            })
            .await;
        let _ = cx.update(|cx| {
            if saved.is_ok() {
                crate::feedback::success(t(cx, "tools.key_saved"), cx);
            } else {
                crate::feedback::error(t(cx, "tools.key_failed"), cx);
            }
        });
    })
    .detach();
}

impl HttpTool {
    pub(super) fn sign_field(
        &mut self,
        kind: usize,
        target: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        let rule =
            cx.new(|cx| InputState::new(window, cx).placeholder("MD5(param1, param2, {signKey})"));
        let remark =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.http.rule_name")));
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t(cx, "tools.remember_key"))
        });
        let names: Vec<_> = self
            .params
            .iter()
            .chain(&self.form)
            .filter(|pair| pair.enabled && pair.data_type != "file" && pair.value != target)
            .map(|pair| pair.key.read(cx).value())
            .filter(|name| !name.is_empty())
            .collect();
        window.spawn(cx, async move |cx| {
            let library = cx.background_executor().spawn(async {
                load_encrypted::<SigningLibrary>("http-signing", SIGN_ID)
            }).await;
            let _ = cx.update(|window, cx| {
                let library = match library {
                    Ok(library) => Some(library),
                    Err(_) => None,
                };
                window.open_dialog(cx, move |dialog, _, cx| {
                    let (rule, remark, key, target, owner) = (rule.clone(), remark.clone(), key.clone(), target.clone(), owner.clone());
                    let choice_rule = rule.clone();
                    let insert_rule = rule.clone();
                    let menu_keys = key.clone();
                    let manage_keys = key.clone();
                    let mut choices = names.clone();
                    choices.push("{signKey}".into());
                    let rules = library.as_ref().map(|library| library.rules.clone()).unwrap_or_default();
                    let keys = library.as_ref().map(|library| library.keys.clone()).unwrap_or_default();
                    let save = library.clone();
                    dialog.title(t(cx, "tools.http.sign"))
                        .child(div().h_flex().gap_2().flex_wrap()
                            .child(Button::new("append-http-sign-field").small().label(t(cx, "tools.sign_pick"))
                                .dropdown_menu(move |mut menu, _, _| {
                                    for name in &choices {
                                        let name = name.clone();
                                        let rule = insert_rule.clone();
                                        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                                            let previous = rule.read(cx).value();
                                            let previous = previous.trim();
                                            let value = if previous.is_empty() { format!("MD5({name})") }
                                                else if let Some((algorithm, fields)) = previous.split_once('(') {
                                                    let fields = fields.trim_end_matches(')').trim();
                                                    if fields.is_empty() { format!("{algorithm}({name})") }
                                                    else { format!("{algorithm}({fields}, {name})") }
                                                } else { return; };
                                            rule.update(cx, |input, cx| input.set_value(value, window, cx));
                                        }));
                                    }
                                    menu
                                }))
                            .child(Button::new("saved-http-sign-rules").small().label(t(cx, "tools.http.sign_rules"))
                                .disabled(rules.is_empty()).dropdown_menu(move |mut menu, _, _| {
                                    for (name, value) in &rules {
                                        let (rule, value) = (choice_rule.clone(), value.clone());
                                        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                                            rule.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
                                        }));
                                    }
                                    menu
                                }))
                            .child(Button::new("choose-http-signing-key").small().label(t(cx, "tools.http.sign_keys"))
                                .dropdown_menu(move |mut menu, _, cx| {
                                    for (name, value) in &keys {
                                        let (key, value) = (menu_keys.clone(), value.clone());
                                        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                                            key.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
                                        }));
                                    }
                                    let key = manage_keys.clone();
                                    menu.item(PopupMenuItem::new(t(cx, "tools.http.key_manage")).on_click(move |_, window, cx| {
                                        select_signing_key(key.clone(), window, cx);
                                    }))
                                })))
                        .child(Input::new(&rule).cleanable(true))
                        .child(Input::new(&key).cleanable(true))
                        .child(Input::new(&remark).cleanable(true))
                        .footer(move |_, _, _, cx| {
                            let (rule, remark, key, target, owner, save) = (rule.clone(), remark.clone(), key.clone(), target.clone(), owner.clone(), save.clone());
                            let save_rule = rule.clone();
                            vec![crate::feedback::footer_actions().child(crate::feedback::close_button(cx))
                                .child(Button::new("save-http-sign-rule").ghost().label(t(cx, "tools.http.sign_rule_save"))
                                    .disabled(save.is_none()).on_click(move |_, window, cx| {
                                        if save.is_none() { return; }
                                        let name = remark.read(cx).value().trim().to_owned();
                                        let text = save_rule.read(cx).value();
                                        if name.is_empty() || name.len() > 128 || text.trim().is_empty() || text.len() > 4096 {
                                            crate::feedback::error(t(cx, "tools.http.invalid"), cx); return;
                                        }
                                        persist_signing(SigningEdit::Rule(name, text.to_string()), window, cx);
                                    }))
                                .child(Button::new("fill-http-signature").primary().label(t(cx, "tools.http.sign_fill"))
                                    .on_click(move |_, window, cx| {
                                        let key = key.read(cx).value();
                                        let rule = rule.read(cx).value();
                                        let _ = owner.update(cx, |this, cx| {
                                            let rows = if kind == 0 { &this.params } else { &this.form };
                                            if this.busy || !rows.iter().any(|pair| pair.value == target) { return; }
                                            let env = this.environments.get(this.environment);
                                            let fields: Result<Vec<_>, _> = this.params.iter().chain(&this.form)
                                                .filter(|pair| pair.value != target && pair.enabled && pair.data_type != "file")
                                                .map(|pair| {
                                                    let name = pair.key.read(cx).value().to_string();
                                                    substitute(&pair.value.read(cx).value(), env, false).map(|value| (name, value))
                                                }).collect();
                                            let fields = match fields {
                                                Ok(fields) => fields,
                                                Err(name) => { crate::feedback::error(crate::locale::tr(cx, "tools.http.variable_missing", &[("name", &name)]), cx); return; }
                                            };
                                            match turbodbn_services::utilities::generate::sign_fields(fields, &rule, &key) {
                                                Ok(result) => {
                                                    target.update(cx, |input, cx| input.set_value(result.digest, window, cx));
                                                    window.close_dialog(cx);
                                                }
                                                Err(error) => crate::feedback::error(crate::utilities::generator_tools::sign_error(&error, cx), cx),
                                            }
                                        });
                                    })).into_any_element()]
                        })
                });
            });
        }).detach();
    }

    fn import_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(cx, "tools.http.import")),
        });
        cx.spawn_in(window, async move |owner, cx| {
            let Ok(Ok(Some(paths))) = files.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let entries = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Read;
                    let mut bytes = Vec::new();
                    std::fs::File::open(path)
                        .map_err(|_| ())?
                        .take((LIMIT + 1) as u64)
                        .read_to_end(&mut bytes)
                        .map_err(|_| ())?;
                    if bytes.len() > LIMIT {
                        return Err(());
                    }
                    let root: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| ())?;
                    parse_apifox(&root)
                })
                .await;
            let _ = owner.clone().update_in(cx, |_, window, cx| {
                let Ok(entries) = entries else {
                    crate::feedback::error(t(cx, "tools.http.import_invalid"), cx);
                    return;
                };
                window.open_dialog(cx, move |dialog, _, cx| {
                    let entries = entries.clone();
                    let owner = owner.clone();
                    dialog
                        .title(t(cx, "tools.http.import"))
                        .child(t(cx, "tools.http.import_notice"))
                        .child(
                            div()
                                .id("http-import-preview")
                                .v_flex()
                                .max_h(px(260.))
                                .overflow_y_scroll()
                                .children(entries.iter().map(|item| {
                                    div().p_1().child(format!(
                                        "{}  {}  {}",
                                        item.group, item.method, item.remark
                                    ))
                                })),
                        )
                        .footer(move |_, _, _, cx| {
                            let (entries, owner) = (entries.clone(), owner.clone());
                            vec![
                                crate::feedback::footer_actions()
                                    .child(crate::feedback::close_button(cx))
                                    .child(
                                        Button::new("confirm-http-import")
                                            .primary()
                                            .label(t(cx, "tools.http.import"))
                                            .on_click(move |_, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    if this.saved.len() + entries.len() > 50 {
                                                        crate::feedback::error(
                                                            t(cx, "tools.limit"),
                                                            cx,
                                                        );
                                                        return;
                                                    }
                                                    this.saved.extend(entries.iter().cloned());
                                                    this.show_saved = true;
                                                    this.persist_saved(cx);
                                                    window.close_dialog(cx);
                                                });
                                            }),
                                    )
                                    .into_any_element(),
                            ]
                        })
                });
            });
        })
        .detach();
    }
}

fn parse_apifox(root: &serde_json::Value) -> Result<Vec<SavedRequest>, ()> {
    fn walk(
        items: &[serde_json::Value],
        group: &str,
        depth: usize,
        result: &mut Vec<SavedRequest>,
    ) -> Result<(), ()> {
        if depth > 16 {
            return Err(());
        }
        for item in items {
            let title = item["name"].as_str().unwrap_or_default().replace('/', "／");
            if let Some(children) = item["items"]
                .as_array()
                .or_else(|| item["children"].as_array())
            {
                let path = if group.is_empty() {
                    title
                } else {
                    format!("{group}/{title}")
                };
                walk(children, &path, depth + 1, result)?;
                continue;
            }
            let Some(api) = item.get("api") else {
                continue;
            };
            let method = api["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
            if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]
                .contains(&method.as_str())
            {
                continue;
            }
            let path = api["path"].as_str().ok_or(())?;
            if path.len() > 16384 || result.len() >= 50 {
                return Err(());
            }
            let mut drafts = vec![Vec::<SavedPair>::new(); 4];
            let mut kinds = vec![Vec::<String>::new(); 4];
            let mut descriptions = vec![Vec::<String>::new(); 4];
            for (index, section) in [(0, "query"), (1, "header"), (3, "cookie")] {
                if let Some(items) = api["parameters"][section].as_array() {
                    for row in items.iter().take(1000) {
                        let Some(name) = row["name"].as_str() else {
                            continue;
                        };
                        let value = row["example"]
                            .as_str()
                            .or_else(|| row["value"].as_str())
                            .unwrap_or_default();
                        drafts[index].push((
                            name.into(),
                            value.into(),
                            row["enabled"].as_bool().unwrap_or(true),
                            None,
                        ));
                        kinds[index].push(row["type"].as_str().unwrap_or("string").into());
                        descriptions[index]
                            .push(row["description"].as_str().unwrap_or_default().into());
                    }
                }
            }
            let request_body = &api["requestBody"];
            let body_type = request_body["type"].as_str().unwrap_or_default();
            let mut mode = "none";
            let mut body = String::new();
            if matches!(
                body_type,
                "json" | "application/json" | "xml" | "application/xml" | "raw" | "text/plain"
            ) {
                mode = match body_type {
                    "json" | "application/json" => "json",
                    "xml" | "application/xml" => "xml",
                    _ => "raw",
                };
                body = request_body["examples"]
                    .as_array()
                    .and_then(|examples| examples.first())
                    .and_then(|example| example["value"].as_str())
                    .unwrap_or_default()
                    .to_owned();
            } else if matches!(
                body_type,
                "multipart/form-data"
                    | "form-data"
                    | "application/x-www-form-urlencoded"
                    | "x-www-form-urlencoded"
            ) {
                mode = if body_type.contains("urlencoded") {
                    "form"
                } else {
                    "file"
                };
                if let Some(items) = request_body["parameters"].as_array() {
                    for row in items.iter().take(1000) {
                        let Some(name) = row["name"].as_str() else {
                            continue;
                        };
                        let kind = row["type"].as_str().unwrap_or("string");
                        let value = row["example"]
                            .as_str()
                            .or_else(|| row["value"].as_str())
                            .unwrap_or_default();
                        drafts[2].push((name.into(), value.into(), kind != "file", None));
                        kinds[2].push(kind.into());
                        descriptions[2]
                            .push(row["description"].as_str().unwrap_or_default().into());
                    }
                }
            }
            let documentation = RequestDocumentation {
                request_schema: request_body["jsonSchema"].clone(),
                request_examples: request_body["examples"].clone(),
                responses: api["responses"].clone(),
                response_examples: api["responseExamples"].clone(),
                path_parameters: api["parameters"]["path"].clone(),
            };
            let mut url = if path.starts_with('/') {
                format!("{{{{baseUrl}}}}{path}")
            } else {
                path.to_owned()
            };
            let query = drafts[0]
                .iter()
                .map(|(name, value, _, _)| (name.clone(), value.clone()))
                .collect();
            if !drafts[0].is_empty()
                && let Ok(updated) = draft_url(&url, &query)
            {
                url = updated;
            }
            result.push(SavedRequest {
                name: title.clone(),
                remark: title,
                group: group.into(),
                method,
                url,
                mode: mode.into(),
                drafts,
                kinds,
                descriptions,
                documentation,
                upload: None,
                headers: vec![],
                fields: vec![],
                cookies: vec![],
                body,
            });
        }
        Ok(())
    }
    let items = root["apiCollection"].as_array().ok_or(())?;
    let mut results = vec![];
    walk(items, "", 0, &mut results)?;
    if results.is_empty() {
        return Err(());
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn imports_json_examples_and_field_descriptions() {
        let fixture = serde_json::json!({
            "apiCollection": [{"name":"folder","items":[{"name":"example","api":{
                "method":"post","path":"/fixture",
                "parameters":{"query":[{"name":"page","type":"integer","example":"1","description":"Page number"}]},
                "requestBody":{"type":"application/json","examples":[{"value":"{\"a\":1}"}],
                    "jsonSchema":{"type":"object","properties":{"a":{"type":"integer","description":"Example field"}}}},
                "responses":[{"code":200,"jsonSchema":{"type":"object"}}],
                "responseExamples":[{"name":"ok","data":"{\"ok\":true}"}]
            }}]}]
        });
        let result = parse_apifox(&fixture).unwrap();
        let entry = &result[0];
        assert_eq!(entry.mode, "json");
        assert_eq!(entry.body, "{\"a\":1}");
        assert_eq!(entry.descriptions[0][0], "Page number");
        assert_eq!(
            entry
                .documentation
                .response_examples
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        assert!(entry.url.contains("page=1"));
    }
    #[::core::prelude::v1::test]
    fn expands_url_queries_without_injecting_extra_fields() {
        let env = Environment {
            name: "fixture".into(),
            entries: vec![
                ("host".into(), "https://example.invalid".into(), "".into()),
                ("value".into(), "a&b=2".into(), "".into()),
            ],
        };
        assert_eq!(
            expand_url("{{host}}/path?q={{value}}", Some(&env)).unwrap(),
            "https://example.invalid/path?q=a%26b%3D2"
        );
        assert!(expand_url("{{host}}/?q={{missing}}", Some(&env)).is_err());
    }
}

pub(super) fn load_encrypted<T: serde::de::DeserializeOwned + Default>(
    name: &str,
    id: u128,
) -> Result<T, String> {
    let path = crate::preferences::Preferences::path().map_err(|_| "tools.key_failed")?;
    let bytes: Vec<u8> = crate::app_store::load(
        &path.with_file_name(format!("{name}.json")),
        name,
        LIMIT,
        |bytes: &Vec<u8>| bytes.len() <= LIMIT,
    )?;
    if bytes.is_empty() {
        return Ok(T::default());
    }
    let text = turbodbn_services::password_protection::unprotect_document(
        uuid::Uuid::from_u128(id),
        &bytes,
    )
    .map_err(|_| "tools.http.store_decrypt")?;
    serde_json::from_str(&text).map_err(|_| "tools.key_failed".into())
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Environment {
    name: String,
    entries: Vec<(String, String, String)>,
}

type Fields = Vec<(String, String)>;

pub(super) struct HistoryRequest {
    method: String,
    url: String,
    label: String,
    date: String,
    time: String,
    pub(super) status: u16,
    pub(super) elapsed: u64,
}

impl HistoryRequest {
    pub(super) fn new(request: &engine::Request, remark: &str) -> Option<Self> {
        let mut url = reqwest::Url::parse(&request.url).ok()?;
        if !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        url.set_query(None);
        url.set_fragment(None);
        let time = chrono::Local::now();
        Some(Self {
            method: request.method.clone(),
            label: if remark.trim().is_empty() {
                format!("{} {}", request.method, url.path())
            } else {
                format!(
                    "{} {}",
                    request.method,
                    remark.trim().chars().take(180).collect::<String>()
                )
            },
            url: url.into(),
            date: time.format("%Y-%m-%d").to_string(),
            time: time.format("%H:%M:%S").to_string(),
            status: 0,
            elapsed: 0,
        })
    }
}

pub(super) struct ActualRequest {
    target: String,
    headers: Fields,
    query: Fields,
    form: Fields,
    body_bytes: usize,
    files: Vec<(String, Option<u64>)>,
}

impl ActualRequest {
    pub(super) fn new(request: &engine::Request) -> Self {
        let mut query = vec![];
        let mut url = reqwest::Url::parse(&request.url).ok();
        if let Some(url) = &mut url {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.set_fragment(None);
            query = url
                .query_pairs()
                .map(|(name, _)| (name.into_owned(), "***".into()))
                .collect();
            url.set_query(None);
            if !query.is_empty() {
                url.query_pairs_mut().extend_pairs(&query);
            }
        }
        let mut headers: Fields = request
            .headers
            .iter()
            .map(|(name, value)| {
                let lower = name.to_ascii_lowercase();
                let value = if lower == "accept" || lower == "content-type" {
                    value.clone()
                } else {
                    "***".into()
                };
                (name.clone(), value)
            })
            .collect();
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            && let Some(content_type) = engine::default_content_type(&request.mode)
        {
            headers.push(("Content-Type".into(), content_type.into()));
        }
        let form = if matches!(request.mode.as_str(), "form" | "file") {
            request
                .fields
                .iter()
                .map(|(name, _)| (name.clone(), "***".into()))
                .collect()
        } else {
            vec![]
        };
        let files = request
            .files
            .iter()
            .filter(|_| request.mode == "file")
            .chain(request.file.iter())
            .filter_map(|(_, path)| {
                path.file_name().map(|name| {
                    (
                        name.to_string_lossy().into_owned(),
                        std::fs::metadata(path).ok().map(|info| info.len()),
                    )
                })
            })
            .collect();
        Self {
            target: format!(
                "{} {}",
                request.method,
                url.map(|url| url.to_string()).unwrap_or_default()
            ),
            headers,
            query,
            form,
            files,
            body_bytes: if matches!(request.mode.as_str(), "json" | "xml" | "raw") {
                request.body.len()
            } else {
                0
            },
        }
    }

    pub(super) fn copy_text(&self) -> String {
        let mut text = self.target.clone();
        for (key, value) in self.headers.iter().chain(&self.query).chain(&self.form) {
            text.push_str(&format!("\n{key}: {value}"));
        }
        for (name, bytes) in &self.files {
            text.push('\n');
            text.push_str(name);
            if let Some(bytes) = bytes {
                text.push_str(&format!(" · {bytes} B"));
            }
        }
        text
    }

    pub(super) fn render(&self, cx: &App) -> impl IntoElement {
        let section = |key, rows: &Fields| {
            div()
                .v_flex()
                .gap_1()
                .child(div().font_semibold().child(t(cx, key)))
                .children(rows.iter().map(|(name, value)| {
                    div()
                        .h_flex()
                        .items_start()
                        .gap_2()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .py_1()
                        .child(div().w_1_3().child(name.clone()))
                        .child(div().flex_1().child(value.clone()))
                }))
        };
        div()
            .id("actual-request-snapshot")
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_2()
            .overflow_y_scroll()
            .child(div().font_semibold().child(self.target.clone()))
            .when(!self.headers.is_empty(), |body| {
                body.child(section("tools.http.headers", &self.headers))
            })
            .when(!self.query.is_empty(), |body| {
                body.child(section("tools.http.params", &self.query))
            })
            .when(!self.form.is_empty(), |body| {
                body.child(section("tools.http.body", &self.form))
            })
            .when(!self.files.is_empty(), |body| {
                body.child(div().v_flex().child(t(cx, "tools.http.upload")).children(
                    self.files.iter().map(|(name, bytes)| {
                        bytes.map_or_else(|| name.clone(), |bytes| format!("{name} · {bytes} B"))
                    }),
                ))
            })
            .when(self.body_bytes > 0, |body| {
                body.child(crate::locale::tr(
                    cx,
                    "tools.http.body_bytes",
                    &[("bytes", &self.body_bytes.to_string())],
                ))
            })
    }
}

pub(super) fn draft_parameters(url: &str) -> Result<Fields, String> {
    if !url.contains("{{") {
        return engine::parameters(url);
    }
    let (main, _) = url.split_once('#').unwrap_or((url, ""));
    let (_, query) = main.split_once('?').unwrap_or((main, ""));
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            Ok((
                turbodbn_services::utilities::url_decode(key, true)?,
                turbodbn_services::utilities::url_decode(value, true)?,
            ))
        })
        .collect()
}

pub(super) fn draft_url(url: &str, pairs: &Fields) -> Result<String, String> {
    if !url.contains("{{") && !pairs.iter().any(|(_, value)| value.contains("{{")) {
        return engine::with_parameters(url, pairs);
    }
    let (main, fragment) = url
        .split_once('#')
        .map_or((url, None), |(main, suffix)| (main, Some(suffix)));
    let mut result = main.split('?').next().unwrap_or_default().to_owned();
    if !pairs.is_empty() {
        result.push('?');
        let encode = |value: &str| {
            turbodbn_services::utilities::url_encode(value)
                .replace("%7B", "{")
                .replace("%7D", "}")
        };
        result.push_str(
            &pairs
                .iter()
                .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
                .collect::<Vec<_>>()
                .join("&"),
        );
    }
    if let Some(fragment) = fragment {
        result.push('#');
        result.push_str(fragment);
    }
    Ok(result)
}

fn substitute(
    text: &str,
    environment: Option<&Environment>,
    encode: bool,
) -> Result<String, String> {
    let mut result = String::new();
    let mut rest = text;
    while let Some((prefix, variable)) = rest.split_once("{{") {
        let (name, tail) = variable
            .split_once("}}")
            .ok_or_else(|| "{{…}}".to_owned())?;
        let value = environment
            .and_then(|env| env.entries.iter().find(|(key, _, _)| key == name))
            .map(|(_, value, _)| value)
            .ok_or_else(|| name.chars().take(128).collect::<String>())?;
        result.push_str(prefix);
        if encode {
            result.push_str(&turbodbn_services::utilities::url_encode(value));
        } else {
            result.push_str(value);
        }
        if result.len() > engine::BODY_LIMIT {
            return Err("{{…}}".into());
        }
        rest = tail;
    }
    result.push_str(rest);
    Ok(result)
}

fn expand_url(url: &str, environment: Option<&Environment>) -> Result<String, String> {
    let (main, _) = url.split_once('#').unwrap_or((url, ""));
    let (base, query) = main
        .split_once('?')
        .map_or((main, None), |(base, query)| (base, Some(query)));
    let mut result = substitute(base, environment, false)?;
    if let Some(query) = query {
        result.push('?');
        result.push_str(&substitute(query, environment, true)?);
    }
    Ok(result)
}

impl HttpTool {
    pub(super) fn resolve_request(
        &self,
        request: &mut engine::Request,
        _: &App,
    ) -> Result<(), String> {
        let env = self.environments.get(self.environment);
        request.url = expand_url(&request.url, env)?;
        for (_, value) in &mut request.fields {
            *value = substitute(value, env, false)?;
        }
        Ok(())
    }

    pub(super) fn history_tabs(&self, cx: &mut Context<Self>) -> Div {
        div().h_flex().gap_1().children(
            [(false, "tools.http.history"), (true, "tools.http.saved")]
                .into_iter()
                .map(|(saved, label)| {
                    Button::new(("http-side-tab", usize::from(saved)))
                        .small()
                        .ghost()
                        .label(t(cx, label))
                        .selected(self.show_saved == saved)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_saved = saved;
                            cx.notify();
                        }))
                }),
        )
    }

    pub(super) fn history_tree(&self, cx: &mut Context<Self>) -> Div {
        let mut groups = Vec::<(&str, Vec<(&str, Vec<&HistoryRequest>)>)>::new();
        for entry in &self.history {
            if groups.last().is_none_or(|(date, _)| *date != entry.date) {
                groups.push((&entry.date, vec![]));
            }
            let Some((_, sections)) = groups.last_mut() else {
                continue;
            };
            if let Some((_, items)) = sections.iter_mut().find(|(_, items)| {
                items
                    .first()
                    .is_some_and(|first| first.method == entry.method && first.url == entry.url)
            }) {
                items.push(entry);
            } else {
                sections.push((&entry.label, vec![entry]));
            }
        }
        let mut tree = div().v_flex().gap_1();
        for (date, sections) in groups {
            let date_key = format!("date:{date}");
            tree = tree.child(self.history_branch(date_key.clone(), date.to_owned(), 0, cx));
            if self.expanded_history.contains(&date_key) {
                for (label, entries) in sections {
                    let key = format!("{date}:{}:{}", entries[0].method, entries[0].url);
                    tree = tree.child(self.history_branch(key.clone(), label.to_owned(), 1, cx));
                    if self.expanded_history.contains(&key) {
                        for entry in entries {
                            let method = entry.method.clone();
                            let url = entry.url.clone();
                            let key = format!("{}:{}:{}", entry.date, entry.time, entry.elapsed);
                            tree = tree.child(
                                div().w_full().pl(px(28.)).child(
                                    Button::new(SharedString::from(key))
                                        .w_full()
                                        .justify_start()
                                        .small()
                                        .ghost()
                                        .label(format!(
                                            "{} · {} · {} ms",
                                            entry.time, entry.status, entry.elapsed
                                        ))
                                        .disabled(self.busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.method = method.clone();
                                            this.saved_target = None;
                                            this.group.clear();
                                            this.mode = "none".into();
                                            this.headers.clear();
                                            this.form.clear();
                                            this.cookies.clear();
                                            this.file = None;
                                            this.result = None;
                                            this.url.update(cx, |input, cx| {
                                                input.set_value(url.clone(), window, cx)
                                            });
                                            cx.notify();
                                        })),
                                ),
                            );
                        }
                    }
                }
            }
        }
        tree
    }

    fn history_branch(
        &self,
        key: String,
        label: String,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.expanded_history.contains(&key);
        div().w_full().pl(px((depth * 12 + 4) as f32)).child(
            Button::new(SharedString::from(key.clone()))
                .w_full()
                .justify_start()
                .small()
                .ghost()
                .icon(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .label(label.chars().take(28).collect::<String>())
                .tooltip(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded_history.remove(&key) {
                        this.expanded_history.insert(key.clone());
                    }
                    cx.notify();
                })),
        )
    }

    pub(super) fn saved_tree(&self, cx: &mut Context<Self>) -> Div {
        let mut tree = div().v_flex().gap_1().child(
            Button::new("import-http-catalog")
                .w_full()
                .justify_start()
                .small()
                .ghost()
                .icon(IconName::FolderOpen)
                .label(t(cx, "tools.http.import"))
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, window, cx| this.import_requests(window, cx))),
        );
        let mut rows: Vec<_> = self.saved.iter().enumerate().collect();
        rows.sort_by(|(_, left), (_, right)| left.group.cmp(&right.group));
        let mut seen = std::collections::HashSet::new();
        for (index, entry) in rows {
            let mut path = String::new();
            let mut depth = 0;
            let mut visible = true;
            for folder in entry.group.split('/').filter(|folder| !folder.is_empty()) {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(folder);
                let key = path.clone();
                let open = self.expanded_saved.contains(&key);
                if seen.insert(key.clone()) {
                    tree = tree.child(
                        div().w_full().pl(px((depth * 12 + 4) as f32)).child(
                            Button::new(SharedString::from(format!("saved-folder:{key}")))
                                .w_full()
                                .justify_start()
                                .small()
                                .ghost()
                                .icon(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .label(folder.chars().take(26).collect::<String>())
                                .tooltip(folder.to_owned())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.expanded_saved.remove(&key) {
                                        this.expanded_saved.insert(key.clone());
                                    }
                                    cx.notify();
                                })),
                        ),
                    );
                }
                depth += 1;
                if !open {
                    visible = false;
                    break;
                }
            }
            if visible {
                let name = if entry.remark.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{} {}", entry.method, entry.remark)
                };
                tree = tree.child(
                    div().w_full().pl(px((depth * 12 + 4) as f32)).child(
                        Button::new(("saved-request", index))
                            .w_full()
                            .justify_start()
                            .small()
                            .ghost()
                            .label(name.chars().take(27).collect::<String>())
                            .tooltip(name.clone())
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_saved(index, window, cx)
                            })),
                    ),
                );
            }
        }
        tree
    }

    pub(super) fn save_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved_target.is_some() {
            self.save_request(cx);
            return;
        }
        let field = cx.new(|cx| InputState::new(window, cx).default_value(self.group.clone()));
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let field = field.clone();
            let owner = owner.clone();
            dialog
                .title(t(cx, "tools.http.save"))
                .child(t(cx, "tools.http.group_path"))
                .child(Input::new(&field).cleanable(true))
                .footer(move |_, _, _, cx| {
                    let field = field.clone();
                    let owner = owner.clone();
                    vec![
                        crate::feedback::footer_actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("confirm-http-group")
                                    .primary()
                                    .label(t(cx, "tools.http.save"))
                                    .on_click(move |_, window, cx| {
                                        let group = field.read(cx).value();
                                        let group = group
                                            .split('/')
                                            .map(str::trim)
                                            .filter(|part| !part.is_empty())
                                            .take(16)
                                            .collect::<Vec<_>>()
                                            .join("/");
                                        let _ = owner.update(cx, |this, cx| {
                                            this.group = group;
                                            this.save_request(cx);
                                        });
                                        window.close_dialog(cx);
                                    }),
                            )
                            .into_any_element(),
                    ]
                })
        });
    }

    pub(super) fn environment_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let names: Vec<_> = self
            .environments
            .iter()
            .map(|item| item.name.clone())
            .collect();
        Button::new("http-environment")
            .icon(IconName::Globe)
            .label(self.environments.get(self.environment).map_or_else(
                || t(cx, "tools.http.environment"),
                |env| env.name.clone().into(),
            ))
            .dropdown_menu(move |mut menu, _, cx| {
                for (index, name) in names.iter().enumerate() {
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.environment = index;
                            cx.notify();
                        });
                    }));
                }
                let owner = owner.clone();
                menu.item(
                    PopupMenuItem::new(t(cx, "tools.http.environment_edit")).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.edit_environment(window, cx));
                        },
                    ),
                )
            })
    }

    fn edit_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.environments.get(self.environment).cloned();
        let owner = cx.entity().downgrade();
        let editor = cx.new(|cx| EnvironmentEditor::new(selected, owner, window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title(t(cx, "tools.http.environment_edit"))
                .w(px(760.))
                .child(editor.clone())
        });
    }
}

struct EnvironmentEditor {
    owner: WeakEntity<HttpTool>,
    name: Entity<InputState>,
    rows: Vec<[Entity<InputState>; 3]>,
    saving: bool,
}
impl EnvironmentEditor {
    fn new(
        selected: Option<Environment>,
        owner: WeakEntity<HttpTool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let selected = selected.unwrap_or(Environment {
            name: String::new(),
            entries: vec![],
        });
        let name = cx.new(|cx| InputState::new(window, cx).default_value(selected.name));
        let mut rows: Vec<_> = selected
            .entries
            .into_iter()
            .map(|(key, value, description)| Self::row([key, value, description], window, cx))
            .collect();
        if rows.is_empty() {
            rows.push(Self::row(Default::default(), window, cx));
        }
        Self {
            owner,
            name,
            rows,
            saving: false,
        }
    }
    fn row(
        values: [String; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Entity<InputState>; 3] {
        values.map(|value| cx.new(|cx| InputState::new(window, cx).default_value(value)))
    }
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let mut entries = Vec::new();
        let mut keys = std::collections::HashSet::new();
        for row in &self.rows {
            let [key, value, description] = row
                .each_ref()
                .map(|field| field.read(cx).value().to_string());
            let key = key.trim().to_owned();
            if key.is_empty() && value.is_empty() && description.is_empty() {
                continue;
            }
            if key.is_empty() || !keys.insert(key.clone()) {
                crate::feedback::error(t(cx, "tools.http.invalid"), cx);
                return;
            }
            entries.push((key, value, description));
        }
        if name.is_empty()
            || name.len() > 128
            || entries.len() > 256
            || entries
                .iter()
                .map(|(k, v, d)| k.len() + v.len() + d.len())
                .sum::<usize>()
                > 65536
        {
            crate::feedback::error(t(cx, "tools.http.invalid"), cx);
            return;
        }
        let Ok(mut environments) = self.owner.update(cx, |this, _| this.environments.clone())
        else {
            return;
        };
        environments.retain(|env| env.name != name);
        if environments.len() >= 32 {
            crate::feedback::error(t(cx, "tools.limit"), cx);
            return;
        }
        environments.insert(0, Environment { name, entries });
        self.saving = true;
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |editor, cx| {
            let work = environments.clone();
            let result = cx
                .background_executor()
                .spawn(async move { save_encrypted("http-environments", ENV_ID, &work) })
                .await;
            let _ = editor.update_in(cx, |this, window, cx| {
                this.saving = false;
                if result.is_ok() {
                    let _ = owner.update(cx, |http, cx| {
                        http.environments = environments;
                        http.environment = 0;
                        http.saved_revision = http.saved_revision.wrapping_add(1);
                        cx.notify();
                    });
                    crate::feedback::success(t(cx, "tools.http.saved"), cx);
                    window.close_dialog(cx);
                } else {
                    crate::feedback::error(t(cx, "tools.key_failed"), cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
impl Render for EnvironmentEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap_2()
            .child(t(cx, "tools.http.environment_name"))
            .child(Input::new(&self.name).cleanable(true).disabled(self.saving))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(div().w(px(160.)).child("KEY"))
                    .child(div().flex_1().child("VALUE"))
                    .child(
                        div()
                            .w(px(170.))
                            .child(t(cx, "tools.http.variable_description")),
                    )
                    .child(div().w(px(32.))),
            )
            .child(
                div()
                    .id("environment-table")
                    .v_flex()
                    .gap_1()
                    .max_h(px(330.))
                    .overflow_y_scroll()
                    .children(self.rows.iter().enumerate().map(|(index, row)| {
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                Input::new(&row[0])
                                    .small()
                                    .cleanable(true)
                                    .disabled(self.saving)
                                    .w(px(160.)),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&row[1])
                                        .small()
                                        .cleanable(true)
                                        .disabled(self.saving),
                                ),
                            )
                            .child(
                                Input::new(&row[2])
                                    .small()
                                    .cleanable(true)
                                    .disabled(self.saving)
                                    .w(px(170.)),
                            )
                            .child(
                                Button::new(("remove-env-row", index))
                                    .small()
                                    .ghost()
                                    .icon(IconName::Minus)
                                    .disabled(self.saving)
                                    .tooltip(t(cx, "tools.http.remove_variable"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.rows.remove(index);
                                        if this.rows.is_empty() {
                                            this.rows.push(Self::row(
                                                Default::default(),
                                                window,
                                                cx,
                                            ));
                                        }
                                        cx.notify();
                                    })),
                            )
                    })),
            )
            .child(
                Button::new("add-env-row")
                    .ghost()
                    .icon(IconName::Plus)
                    .label(t(cx, "tools.http.add"))
                    .disabled(self.saving || self.rows.len() >= 256)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.rows.push(Self::row(Default::default(), window, cx));
                        cx.notify();
                    })),
            )
            .child(
                crate::feedback::actions()
                    .child(crate::feedback::close_button(cx).disabled(self.saving))
                    .child(
                        Button::new("save-env-table")
                            .primary()
                            .label(t(cx, "feedback.confirm"))
                            .loading(self.saving)
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
