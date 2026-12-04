//! Explicit one-shot HTTP requests. No retries, persistent cookies or request logging.
use reqwest::{
    Method, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use std::{
    io::Read,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
pub const BODY_LIMIT: usize = 4 * 1024 * 1024;
#[derive(Clone, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub mode: String,
    pub body: String,
    pub fields: Vec<(String, String)>,
    pub file: Option<(String, PathBuf)>,
    pub files: Vec<(String, PathBuf)>,
}
pub struct Response {
    pub status: u16,
    pub reason: String,
    pub elapsed_ms: u64,
    pub bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub content_type: String,
}
fn error() -> String {
    "tools.http.invalid".into()
}
pub fn parameters(url: &str) -> Result<Vec<(String, String)>, String> {
    let url = Url::parse(url).map_err(|_| error())?;
    Ok(url
        .query_pairs()
        .map(|(k, v)| (k.into(), v.into()))
        .collect())
}
pub fn with_parameters(url: &str, parameters: &[(String, String)]) -> Result<String, String> {
    let mut url = Url::parse(url).map_err(|_| error())?;
    url.set_query(None);
    if !parameters.is_empty() {
        url.query_pairs_mut()
            .extend_pairs(parameters.iter().map(|(k, v)| (k, v)));
    }
    Ok(url.to_string())
}
pub fn default_content_type(mode: &str) -> Option<&'static str> {
    match mode {
        "json" => Some("application/json"),
        "xml" => Some("application/xml"),
        "form" => Some("application/x-www-form-urlencoded"),
        "raw" => Some("text/plain; charset=utf-8"),
        "binary" => Some("application/octet-stream"),
        _ => None,
    }
}
pub fn send(request: Request, cancel: Arc<AtomicBool>) -> Result<Response, String> {
    let started = Instant::now();
    if request.url.len() > 16384
        || request.body.len() > BODY_LIMIT
        || request.headers.len() > 128
        || request.fields.len() > 1000
        || request
            .fields
            .iter()
            .map(|(k, v)| k.len().saturating_add(v.len()))
            .sum::<usize>()
            > BODY_LIMIT
    {
        return Err("tools.limit".into());
    }
    let url = Url::parse(&request.url).map_err(|_| error())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(error());
    }
    let method = Method::from_bytes(request.method.as_bytes()).map_err(|_| error())?;
    if !matches!(
        method,
        Method::GET
            | Method::POST
            | Method::PUT
            | Method::PATCH
            | Method::DELETE
            | Method::HEAD
            | Method::OPTIONS
    ) {
        return Err(error());
    }
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| error())?;
    let mut headers = HeaderMap::new();
    for (name, value) in request.headers {
        if name.len() + value.len() > 16384 {
            return Err("tools.limit".into());
        }
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| error())?;
        if matches!(
            name.as_str(),
            "host" | "content-length" | "transfer-encoding"
        ) {
            return Err(error());
        }
        headers.append(name, HeaderValue::from_str(&value).map_err(|_| error())?);
    }
    if !headers.contains_key("content-type")
        && let Some(value) = default_content_type(&request.mode)
    {
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            HeaderValue::from_static(value),
        );
    }
    let content_type = headers.contains_key("content-type");
    let mut builder = client.request(method, url).headers(headers);
    builder = match request.mode.as_str() {
        "json" => {
            let _: serde_json::Value = serde_json::from_str(&request.body).map_err(|_| error())?;
            if !content_type {
                builder = builder.header("Content-Type", "application/json");
            }
            builder.body(request.body)
        }
        "form" => builder.form(&request.fields),
        "file" => {
            let mut form = reqwest::blocking::multipart::Form::new();
            for (k, v) in request.fields {
                form = form.text(k, v);
            }
            if content_type {
                return Err("tools.http.multipart_type".into());
            }
            let mut files = request.files;
            if let Some(file) = request.file {
                files.push(file);
            }
            if files.len() > 16 {
                return Err("tools.limit".into());
            }
            for (name, path) in files {
                let file = std::fs::File::open(&path).map_err(|_| error())?;
                let size = file.metadata().map_err(|_| error())?.len();
                if name.is_empty() || size > 16 * 1024 * 1024 {
                    return Err("tools.limit".into());
                }
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("upload.bin")
                    .to_string();
                form = form.part(
                    name,
                    reqwest::blocking::multipart::Part::reader_with_length(file, size)
                        .file_name(filename),
                );
            }
            builder.multipart(form)
        }
        "xml" => {
            roxmltree::Document::parse(&request.body).map_err(|_| error())?;
            if !content_type {
                builder = builder.header("Content-Type", "application/xml");
            }
            builder.body(request.body)
        }
        "binary" => {
            let (_, path) = request.file.ok_or_else(error)?;
            let file = std::fs::File::open(path).map_err(|_| error())?;
            let size = file.metadata().map_err(|_| error())?.len();
            if size > 16 * 1024 * 1024 {
                return Err("tools.limit".into());
            }
            if !content_type {
                builder = builder.header("Content-Type", "application/octet-stream");
            }
            builder.body(reqwest::blocking::Body::sized(file, size))
        }
        "raw" => builder.body(request.body),
        "none" => builder,
        _ => return Err(error()),
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("tools.http.cancelled".into());
    }
    let mut response = builder.send().map_err(|e| {
        if e.is_timeout() {
            "tools.http.timeout"
        } else if e.is_connect() {
            "tools.http.connect"
        } else {
            "tools.http.failed"
        }
        .to_string()
    })?;
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let headers = response
        .headers()
        .iter()
        .take(128)
        .map(|(k, v)| {
            (
                k.to_string(),
                v.to_str()
                    .unwrap_or("[binary]")
                    .chars()
                    .take(8192)
                    .collect(),
            )
        })
        .collect();
    let mut bytes = Vec::new();
    let mut block = [0u8; 8192];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("tools.http.cancelled".into());
        }
        let n = response.read(&mut block).map_err(|_| "tools.http.failed")?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > BODY_LIMIT {
            return Err("tools.http.large".into());
        }
        bytes.extend_from_slice(&block[..n]);
    }
    let body = if let Some(charset) = content_type
        .split(';')
        .find_map(|p| p.trim().strip_prefix("charset="))
    {
        encoding_rs::Encoding::for_label(charset.trim_matches('"').as_bytes())
            .map(|encoding| encoding.decode(&bytes).0.into_owned())
            .unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned())
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(Response {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").into(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        bytes: bytes.len(),
        headers,
        body,
        content_type,
    })
}
pub fn safe_html(html: &str) -> String {
    fn render(element: scraper::ElementRef<'_>, out: &mut String, depth: usize) {
        if depth > 64 || out.len() > BODY_LIMIT {
            return;
        }
        let tag = element.value().name();
        if [
            "script", "style", "iframe", "object", "embed", "link", "img", "video", "audio",
            "source", "svg", "form", "input", "button", "meta",
        ]
        .contains(&tag)
        {
            return;
        }
        let allowed = [
            "p",
            "div",
            "span",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "table",
            "thead",
            "tbody",
            "tr",
            "th",
            "td",
            "ul",
            "ol",
            "li",
            "pre",
            "code",
            "blockquote",
            "strong",
            "em",
            "b",
            "i",
            "br",
            "hr",
        ]
        .contains(&tag);
        if allowed {
            out.push('<');
            out.push_str(tag);
            out.push('>');
        }
        for child in element.children() {
            if out.len() > BODY_LIMIT {
                break;
            }
            match child.value() {
                scraper::node::Node::Text(text) => out.push_str(
                    &text
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;"),
                ),
                scraper::node::Node::Element(_) => {
                    if let Some(child) = scraper::ElementRef::wrap(child) {
                        render(child, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
        if allowed && !matches!(tag, "br" | "hr") {
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
    }
    let document = scraper::Html::parse_document(html);
    let mut out = String::new();
    render(document.root_element(), &mut out, 0);
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn params_roundtrip_preserves_duplicates_and_unicode() {
        let p = parameters("https://example.test/?a=1&a=2&q=%E4%B8%AD%E6%96%87").unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!(
            parameters(&with_parameters("https://example.test/path", &p).unwrap()).unwrap(),
            p
        );
    }
    #[test]
    fn html_does_not_load_or_execute() {
        let text = safe_html(
            "<h1>Hello</h1><script>secretScript</script><img src='https://example.test'><p>World</p>",
        );
        assert!(text.contains("Hello") && text.contains("World"));
        assert!(!text.contains("secretScript"));
    }
    #[test]
    fn owned_http_multipart_and_json_requests() {
        use std::{io::Write, net::TcpListener};
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"fixture upload").unwrap();
        for mode in ["json", "file", "binary", "form", "xml", "raw"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let mode_check = mode.to_string();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut data = Vec::new();
                let mut b = [0];
                while !data.ends_with(b"\r\n\r\n") {
                    socket.read_exact(&mut b).unwrap();
                    data.push(b[0]);
                }
                let head = String::from_utf8(data).unwrap();
                assert!(head.starts_with("POST /?x=1&x=2"));
                if let Some(expected) = default_content_type(&mode_check) {
                    assert!(
                        head.to_ascii_lowercase()
                            .contains(&format!("content-type: {expected}"))
                    );
                }
                let length = head
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                    .unwrap()
                    .1
                    .trim()
                    .parse::<usize>()
                    .unwrap();
                let mut body = vec![0; length];
                socket.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                if mode_check == "json" {
                    assert_eq!(body, "{\"fixture\":1}");
                } else if mode_check == "binary" {
                    assert_eq!(body, "fixture upload");
                } else if mode_check == "form" {
                    assert!(body.contains("field=value"));
                } else if mode_check == "raw" {
                    assert_eq!(body, "{\"fixture\":1}");
                } else if mode_check == "xml" {
                    assert_eq!(body, "<fixture>1</fixture>");
                } else {
                    assert!(body.contains("fixture upload"));
                    assert!(body.contains("name=\"upload\""));
                    assert!(body.contains("name=\"field\""));
                }
                socket.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            });
            let response = send(
                Request {
                    method: "POST".into(),
                    url: format!("http://127.0.0.1:{port}/?x=1&x=2"),
                    mode: mode.into(),
                    body: if mode == "xml" {
                        "<fixture>1</fixture>".into()
                    } else {
                        "{\"fixture\":1}".into()
                    },
                    fields: vec![("field".into(), "value".into())],
                    file: Some(("upload".into(), file.path().into())),
                    ..Default::default()
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
            assert_eq!(response.status, 204);
            server.join().unwrap();
        }
    }
    #[test]
    fn owned_http_json_and_headers() {
        use std::{io::Write, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut data = Vec::new();
            let mut b = [0];
            while !data.ends_with(b"\r\n\r\n") {
                socket.read_exact(&mut b).unwrap();
                data.push(b[0]);
            }
            socket.write_all(b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}").unwrap();
        });
        let response = send(
            Request {
                method: "GET".into(),
                url: format!("http://127.0.0.1:{port}/"),
                mode: "none".into(),
                ..Default::default()
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(response.status, 201);
        assert_eq!(response.body, "{\"ok\":true}");
        server.join().unwrap();
    }
}
