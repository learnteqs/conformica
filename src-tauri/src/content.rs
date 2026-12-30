//! Custom-scheme content server (FR-LCH-01).
//!
//! Serves the *active package's* extracted files to the webview over a Tauri
//! custom URI scheme, on a content origin distinct from the inspector's
//! `tauri://` origin (see the 2026-06-08 SPIKE in `docs/decisions.md`). Nothing
//! outside the package root is exposed: any request path that escapes the root
//! — `..` (even percent-encoded), absolute, or resolving through a symlink that
//! points out — is a 404, never a read. `Content-Type` comes from a fixed
//! extension table (engines enforce strict MIME for module scripts and SVG), and
//! requests carrying a `Range` header get `206 Partial Content` so `<audio>` and
//! `<video>` can seek.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use tauri::http::{header, HeaderValue, Method, Request, Response, StatusCode};

// WebView2 (and Android) serve a custom scheme from `http://<scheme>.localhost`, the
// other engines from `<scheme>://localhost`. A macro, because `concat!` needs a literal.
#[cfg(any(windows, target_os = "android"))]
macro_rules! content_origin {
    () => {
        "http://content.localhost"
    };
}
#[cfg(not(any(windows, target_os = "android")))]
macro_rules! content_origin {
    () => {
        "content://localhost"
    };
}

/// The origin package files are served from in this platform's webview.
pub const ORIGIN: &str = content_origin!();

/// CSP applied to served content documents. Permissive on script (arbitrary
/// authored SCOs need inline/eval) but bounds *egress* — connections to the content
/// origin only, self-only form posts, no remote subresources — so untrusted content
/// can't phone home. Isolation from the inspector is the cross-origin boundary, not
/// this (see the 2026-06-08 SPIKE in docs/decisions.md). `frame-ancestors` is
/// intentionally unset: the cross-origin inspector must be able to frame this.
///
/// `connect-src` lets a course read its own package with `fetch` or `XMLHttpRequest`,
/// which many do before they show anything. It names the exact [`ORIGIN`] rather than
/// `'self'`, which on Windows would also cover `ws://content.localhost`: a WebSocket
/// that no custom scheme answers, so it would reach a real local port. `data:` and
/// `blob:` hold data the page already has and connect nowhere. Everything else stays
/// refused, the embedded loopback server and Tauri's IPC endpoint included.
/// Phase 2 adds the loopback LRS.
const CONTENT_CSP: &str = concat!(
    "default-src 'self' content: http://content.localhost https://content.localhost data: blob:; ",
    "script-src 'self' content: http://content.localhost https://content.localhost 'unsafe-inline' 'unsafe-eval'; ",
    "style-src 'self' content: http://content.localhost https://content.localhost 'unsafe-inline'; ",
    "img-src 'self' content: http://content.localhost https://content.localhost data: blob:; ",
    "media-src 'self' content: http://content.localhost https://content.localhost data: blob:; ",
    "font-src 'self' content: http://content.localhost https://content.localhost data:; ",
    "connect-src ",
    content_origin!(),
    " data: blob:; ",
    "form-action 'self'; object-src 'none'; base-uri 'self'",
);

/// For what the content CSP doesn't cover, WebRTC above all: WebView2 takes this header
/// as the full list of where a page and its workers may connect, and WebRTC is off
/// unless it says otherwise. WebKit ignores it; `webrtc.rs` has the other systems.
const CONNECTION_ALLOWLIST: &str = "(response-origin)";

/// The Conformica content-frame runtime, embedded so a package can never reach
/// or replace it: the wrapper host document and the vendored scorm-again bundle
/// (see src-tauri/runtime/README.md).
const HOST_HTML: &str = include_str!("../runtime/host.html");
const SCORM_AGAIN: &[u8] = include_bytes!("../runtime/scorm-again.min.js");

/// Build the HTTP response for a content request against `root` (the active
/// package's extracted directory). Pure and synchronous so it is unit-testable
/// without a webview; the Tauri handler calls it on a blocking thread.
pub fn serve(root: &Path, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let mut response = match *request.method() {
        // Some web servers answer a POST to a file like a GET, and a course may post a
        // form to one of its own pages.
        Method::GET | Method::POST => read(root, request),
        Method::HEAD => {
            let mut response = read(root, request);
            response.body_mut().clear();
            response
        }
        // Nothing is ever written, so a course must not read success from a PUT.
        _ => method_not_allowed(),
    };
    // On every response, errors included: a course can frame and script those too.
    response.headers_mut().insert(
        "connection-allowlist",
        HeaderValue::from_static(CONNECTION_ALLOWLIST),
    );
    response
}

fn read(root: &Path, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let uri_path = request.uri().path();
    // Conformica's own content-frame runtime (the wrapper + scorm-again), served
    // from a reserved prefix that no package file can shadow.
    if let Some(asset) = uri_path.strip_prefix("/__conformica__/") {
        return serve_runtime(asset);
    }
    let Some(path) = resolve_under_root(root, uri_path) else {
        return not_found();
    };
    let mime = content_type(&path);
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(_) => return not_found(),
    };
    let total = match file.metadata() {
        Ok(meta) => meta.len(),
        Err(_) => return not_found(),
    };
    match range_header(request) {
        // Read only the requested slice — never the whole (possibly huge) file,
        // so a media seek doesn't materialize the entire file (Prime Directive 2).
        Some(range) => match resolve_range(range, total) {
            Some((start, end)) => match read_slice(&mut file, start, end) {
                Some(slice) => partial(slice, start, end, total, mime),
                None => not_found(),
            },
            None => range_unsatisfiable(total),
        },
        None => match read_all(&mut file, total) {
            Some(bytes) => full(bytes, mime),
            None => not_found(),
        },
    }
}

/// Read exactly the inclusive byte range `[start, end]` by seeking, so peak
/// memory is the slice size, not the file size.
fn read_slice(file: &mut File, start: u64, end: u64) -> Option<Vec<u8>> {
    let len = (end - start + 1) as usize;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn read_all(file: &mut File, total: u64) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(total as usize);
    file.read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Resolve a request path to a real file strictly inside `root`, or `None` if it
/// escapes, is missing, or is not a file. Percent-decodes first so an encoded
/// `..` is caught; canonicalizes last so a symlink can't escape either.
fn resolve_under_root(root: &Path, uri_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(uri_path)?;
    let rel = decoded.trim_start_matches('/');
    if rel.is_empty() {
        return None;
    }
    let rel_path = Path::new(rel);
    // Only ordinary segments — reject `..`, absolute roots, and Windows prefixes.
    if rel_path
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let canonical = root.join(rel_path).canonicalize().ok()?;
    let root_canonical = root.canonicalize().ok()?;
    if !canonical.starts_with(&root_canonical) || !canonical.is_file() {
        return None;
    }
    Some(canonical)
}

fn full(bytes: Vec<u8>, mime: &str) -> Response<Vec<u8>> {
    let len = bytes.len();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_CSP)
        .header(header::CONTENT_LENGTH, len)
        // Package content is session-specific; never let the webview serve a
        // stale copy after a new package loads at the same path.
        .header(header::CACHE_CONTROL, "no-store")
        .body(bytes)
        .unwrap()
}

fn partial(slice: Vec<u8>, start: u64, end: u64, total: u64, mime: &str) -> Response<Vec<u8>> {
    let len = slice.len();
    Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_TYPE, mime)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_CSP)
        .header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        )
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, "no-store")
        .body(slice)
        .unwrap()
}

fn range_unsatisfiable(total: u64) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_CSP)
        .header(header::CONTENT_RANGE, format!("bytes */{total}"))
        .body(Vec::new())
        .unwrap()
}

/// Carries the CSP like every other response: a course can frame a missing path and
/// script that empty same-origin document, which must not be able to reach the network.
fn not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_CSP)
        .body(Vec::new())
        .unwrap()
}

fn method_not_allowed() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::METHOD_NOT_ALLOWED)
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_CSP)
        .header(header::ALLOW, "GET, HEAD, POST")
        .body(Vec::new())
        .unwrap()
}

/// Serve an embedded runtime asset by name (the wrapper host + scorm-again).
fn serve_runtime(asset: &str) -> Response<Vec<u8>> {
    let (bytes, mime): (Vec<u8>, &str) = match asset {
        "host.html" => (HOST_HTML.as_bytes().to_vec(), "text/html; charset=utf-8"),
        "scorm-again.min.js" => (SCORM_AGAIN.to_vec(), "text/javascript; charset=utf-8"),
        _ => return not_found(),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_CSP)
        .body(bytes)
        .unwrap()
}

/// A single `Range: bytes=…` request as `(start, end)`, either side optional
/// (`bytes=START-`, `bytes=-SUFFIX`). Only the first range of a set is honoured.
fn range_header(request: &Request<Vec<u8>>) -> Option<(Option<u64>, Option<u64>)> {
    let spec = request
        .headers()
        .get(header::RANGE)?
        .to_str()
        .ok()?
        .strip_prefix("bytes=")?;
    let (start, end) = spec.split(',').next()?.trim().split_once('-')?;
    let start = if start.is_empty() {
        None
    } else {
        Some(start.parse().ok()?)
    };
    let end = if end.is_empty() {
        None
    } else {
        Some(end.parse().ok()?)
    };
    if start.is_none() && end.is_none() {
        return None;
    }
    Some((start, end))
}

/// Clamp a requested range to a concrete inclusive `[start, end]` within `total`,
/// or `None` if unsatisfiable.
fn resolve_range(range: (Option<u64>, Option<u64>), total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let (start, end) = match range {
        (Some(s), Some(e)) => (s, e.min(total - 1)),
        (Some(s), None) => (s, total - 1),
        (None, Some(suffix)) if suffix > 0 => (total.saturating_sub(suffix), total - 1),
        _ => return None,
    };
    if start > end || start >= total {
        return None;
    }
    Some((start, end))
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = bytes.get(i + 1).copied().and_then(hex_val)?;
            let lo = bytes.get(i + 2).copied().and_then(hex_val)?;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Fixed extension → MIME map. Engines enforce strict MIME for module scripts
/// (`.mjs`/`.js`) and refuse to sniff SVG, so these are exact, not guessed; the
/// table is the single source of truth (`nosniff` is sent alongside).
fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        // No charset: it would override the encoding the file itself declares.
        "xml" | "xsd" | "xsl" | "xslt" => "application/xml",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/vnd.microsoft.icon",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "weba" => "audio/webm",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(path: &str) -> Request<Vec<u8>> {
        Request::builder().uri(path).body(Vec::new()).unwrap()
    }

    fn req_method(method: Method, path: &str) -> Request<Vec<u8>> {
        Request::builder()
            .method(method)
            .uri(path)
            .body(Vec::new())
            .unwrap()
    }

    fn req_range(path: &str, range: &str) -> Request<Vec<u8>> {
        Request::builder()
            .uri(path)
            .header(header::RANGE, range)
            .body(Vec::new())
            .unwrap()
    }

    fn header_str(resp: &Response<Vec<u8>>, name: header::HeaderName) -> Option<String> {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    #[test]
    fn serves_a_file_with_correct_type_and_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html/>").unwrap();
        let resp = serve(dir.path(), &req("/index.html"));
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            header_str(&resp, header::CONTENT_TYPE).as_deref(),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(
            header_str(&resp, header::X_CONTENT_TYPE_OPTIONS).as_deref(),
            Some("nosniff")
        );
        assert_eq!(
            header_str(&resp, header::ACCEPT_RANGES).as_deref(),
            Some("bytes")
        );
        assert_eq!(resp.body(), b"<html/>");
    }

    #[test]
    fn responses_carry_an_egress_bounding_csp() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html/>").unwrap();
        let resp = serve(dir.path(), &req("/index.html"));
        let csp = header_str(&resp, header::CONTENT_SECURITY_POLICY).unwrap_or_default();
        assert_eq!(csp, CONTENT_CSP);
        assert!(csp.contains("object-src 'none'"));
    }

    #[test]
    fn content_connects_to_its_own_origin_only() {
        let connect: Vec<&str> = CONTENT_CSP
            .split(';')
            .map(str::trim)
            .filter(|directive| directive.starts_with("connect-src"))
            .collect();
        assert_eq!(connect, [format!("connect-src {ORIGIN} data: blob:")]);
        assert_eq!(
            ORIGIN,
            if cfg!(windows) {
                "http://content.localhost"
            } else {
                "content://localhost"
            }
        );
    }

    #[test]
    fn no_other_origin_is_allowed_to_read_a_response() {
        // A data: page or the inspector must not get at package files through CORS.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.json"), "{}").unwrap();
        for resp in [
            serve(dir.path(), &req("/a.json")),
            serve(dir.path(), &req("/missing.json")),
            serve(dir.path(), &req("/__conformica__/host.html")),
            serve(dir.path(), &req_method(Method::OPTIONS, "/a.json")),
        ] {
            assert_eq!(header_str(&resp, header::ACCESS_CONTROL_ALLOW_ORIGIN), None);
        }
    }

    #[test]
    fn every_response_carries_the_connection_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.html"), "page").unwrap();
        for request in [
            req("/a.html"),
            req_range("/a.html", "bytes=0-1"),
            req_range("/a.html", "bytes=50-60"),
            req("/missing.html"),
            req("/__conformica__/host.html"),
            req_method(Method::PUT, "/a.html"),
        ] {
            let resp = serve(dir.path(), &request);
            assert_eq!(
                resp.headers()
                    .get("connection-allowlist")
                    .map(|v| v.as_bytes()),
                Some(CONNECTION_ALLOWLIST.as_bytes()),
                "{}",
                resp.status()
            );
        }
    }

    #[test]
    fn a_course_reads_its_data_files_in_the_background() {
        let root = crate::testsupport::fixtures_root().join("scorm12/background-files");
        for (path, mime) in [
            ("/data/lesson.json", "application/json; charset=utf-8"),
            ("/data/lesson.json?v=2", "application/json; charset=utf-8"),
            ("/data/glossary.xml", "application/xml"),
            ("/data/picture.svg", "image/svg+xml"),
        ] {
            let resp = serve(&root, &req(path));
            assert_eq!(resp.status(), StatusCode::OK, "{path}");
            assert_eq!(
                header_str(&resp, header::CONTENT_TYPE).as_deref(),
                Some(mime),
                "{path}"
            );
            assert!(!resp.body().is_empty(), "{path}");
        }
    }

    #[test]
    fn head_has_the_headers_of_get_and_no_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.json"), "{}").unwrap();
        let get = serve(dir.path(), &req("/a.json"));
        let head = serve(dir.path(), &req_method(Method::HEAD, "/a.json"));
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers(), get.headers());
        assert!(head.body().is_empty());
        let missing = serve(dir.path(), &req_method(Method::HEAD, "/nope.json"));
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_write_is_refused_and_a_posted_form_still_gets_its_page() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.html"), "page").unwrap();
        for method in [Method::PUT, Method::DELETE, Method::PATCH] {
            let resp = serve(dir.path(), &req_method(method, "/a.html"));
            assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
            assert!(resp.body().is_empty());
            assert_eq!(
                header_str(&resp, header::CONTENT_SECURITY_POLICY).as_deref(),
                Some(CONTENT_CSP)
            );
        }
        let posted = serve(dir.path(), &req_method(Method::POST, "/a.html"));
        assert_eq!(posted.body(), b"page");
    }

    #[test]
    fn serves_a_nested_asset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("assets")).unwrap();
        std::fs::write(dir.path().join("assets/app.js"), "x").unwrap();
        let resp = serve(dir.path(), &req("/assets/app.js"));
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            header_str(&resp, header::CONTENT_TYPE).as_deref(),
            Some("text/javascript; charset=utf-8")
        );
    }

    #[test]
    fn parent_escape_is_not_served() {
        let dir = tempfile::tempdir().unwrap();
        // A secret next to (outside) the package root.
        std::fs::write(dir.path().join("secret.txt"), "TOP SECRET").unwrap();
        let root = dir.path().join("pkg");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("index.html"), "ok").unwrap();
        let resp = serve(&root, &req("/../secret.txt"));
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert!(resp.body().is_empty());
    }

    #[test]
    fn percent_encoded_escape_is_not_served() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("secret.txt"), "TOP SECRET").unwrap();
        let root = dir.path().join("pkg");
        std::fs::create_dir(&root).unwrap();
        // %2e%2e%2f == "../"
        let resp = serve(&root, &req("/%2e%2e%2fsecret.txt"));
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn missing_file_is_404() {
        let dir = tempfile::tempdir().unwrap();
        let resp = serve(dir.path(), &req("/nope.html"));
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        // An empty same-origin document must not escape the egress bound.
        assert_eq!(
            header_str(&resp, header::CONTENT_SECURITY_POLICY).as_deref(),
            Some(CONTENT_CSP)
        );
    }

    #[test]
    fn directory_is_not_served() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let resp = serve(dir.path(), &req("/sub"));
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn content_types_are_exact() {
        for (name, expected) in [
            ("a.mjs", "text/javascript; charset=utf-8"),
            ("a.svg", "image/svg+xml"),
            ("a.mp4", "video/mp4"),
            ("a.woff2", "font/woff2"),
            ("a.xml", "application/xml"),
            ("a.wasm", "application/wasm"),
            ("a.unknownext", "application/octet-stream"),
        ] {
            assert_eq!(content_type(Path::new(name)), expected, "{name}");
        }
    }

    #[test]
    fn range_request_returns_206_with_the_slice() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"0123456789").unwrap();
        let resp = serve(dir.path(), &req_range("/clip.mp4", "bytes=2-5"));
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(resp.body(), b"2345");
        assert_eq!(
            header_str(&resp, header::CONTENT_RANGE).as_deref(),
            Some("bytes 2-5/10")
        );
        assert_eq!(
            header_str(&resp, header::CONTENT_LENGTH).as_deref(),
            Some("4")
        );
        // The nosniff + egress-bounding guards must ride the 206 path too, not
        // just whole-file responses (a media SCO is still untrusted content).
        assert_eq!(
            header_str(&resp, header::X_CONTENT_TYPE_OPTIONS).as_deref(),
            Some("nosniff")
        );
        assert_eq!(
            header_str(&resp, header::CONTENT_SECURITY_POLICY).as_deref(),
            Some(CONTENT_CSP)
        );
    }

    #[test]
    fn open_ended_and_suffix_ranges() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"0123456789").unwrap();
        // bytes=7- → to end
        let to_end = serve(dir.path(), &req_range("/clip.mp4", "bytes=7-"));
        assert_eq!(to_end.body(), b"789");
        assert_eq!(
            header_str(&to_end, header::CONTENT_RANGE).as_deref(),
            Some("bytes 7-9/10")
        );
        // bytes=-3 → last three
        let suffix = serve(dir.path(), &req_range("/clip.mp4", "bytes=-3"));
        assert_eq!(suffix.body(), b"789");
    }

    #[test]
    fn unsatisfiable_range_is_416() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"0123456789").unwrap();
        let resp = serve(dir.path(), &req_range("/clip.mp4", "bytes=50-60"));
        assert_eq!(resp.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            header_str(&resp, header::CONTENT_SECURITY_POLICY).as_deref(),
            Some(CONTENT_CSP)
        );
        assert_eq!(
            header_str(&resp, header::CONTENT_RANGE).as_deref(),
            Some("bytes */10")
        );
    }

    // APP-04: pathological Range headers (overflowing, inverted, garbage) must
    // never panic — they fall back to a full response or a 416 (Prime Directive 2).
    #[test]
    fn pathological_range_headers_never_panic() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"0123456789").unwrap();
        for spec in [
            "bytes=99999999999999999999-",  // start > u64::MAX
            "bytes=18446744073709551615-0", // u64::MAX start, start>end
            "bytes=5-2",                    // inverted
            "bytes=-99999999999999999999",  // overflowing suffix
            "bytes=abc-def",                // non-numeric
            "bytes=,,,",                    // garbage
        ] {
            let status = serve(dir.path(), &req_range("/clip.mp4", spec)).status();
            assert!(
                status == StatusCode::OK
                    || status == StatusCode::PARTIAL_CONTENT
                    || status == StatusCode::RANGE_NOT_SATISFIABLE,
                "range {spec:?} produced {status}"
            );
        }
    }

    #[test]
    fn serves_a_sco_with_relative_assets_from_a_fixture() {
        // The relative-assets SCO references ./assets/style.css and ./assets/logo.svg;
        // the webview resolves those against the content origin and fetches them here.
        let root = crate::testsupport::fixtures_root().join("scorm12/relative-assets");
        assert_eq!(serve(&root, &req("/index.html")).status(), StatusCode::OK);
        let css = serve(&root, &req("/assets/style.css"));
        assert_eq!(css.status(), StatusCode::OK);
        assert_eq!(
            header_str(&css, header::CONTENT_TYPE).as_deref(),
            Some("text/css; charset=utf-8")
        );
        let svg = serve(&root, &req("/assets/logo.svg"));
        assert_eq!(
            header_str(&svg, header::CONTENT_TYPE).as_deref(),
            Some("image/svg+xml")
        );
    }

    #[test]
    fn serves_the_runtime_wrapper_from_the_reserved_path() {
        let dir = tempfile::tempdir().unwrap();
        let host = serve(dir.path(), &req("/__conformica__/host.html"));
        assert_eq!(host.status(), StatusCode::OK);
        assert_eq!(
            header_str(&host, header::CONTENT_TYPE).as_deref(),
            Some("text/html; charset=utf-8")
        );
        assert!(String::from_utf8_lossy(host.body()).contains("API_1484_11"));
        // The embedded runtime is served from the content origin like package
        // files, so it carries the same nosniff + egress-bounding CSP.
        assert_eq!(
            header_str(&host, header::X_CONTENT_TYPE_OPTIONS).as_deref(),
            Some("nosniff")
        );
        assert_eq!(
            header_str(&host, header::CONTENT_SECURITY_POLICY).as_deref(),
            Some(CONTENT_CSP)
        );
        let lib = serve(dir.path(), &req("/__conformica__/scorm-again.min.js"));
        assert_eq!(lib.status(), StatusCode::OK);
        assert!(header_str(&lib, header::CONTENT_TYPE)
            .unwrap_or_default()
            .starts_with("text/javascript"));
        assert_eq!(
            serve(dir.path(), &req("/__conformica__/nope.js")).status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn reserved_runtime_path_is_not_shadowed_by_package_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("__conformica__")).unwrap();
        std::fs::write(dir.path().join("__conformica__/host.html"), "PACKAGE OWNED").unwrap();
        let host = serve(dir.path(), &req("/__conformica__/host.html"));
        assert_eq!(host.status(), StatusCode::OK);
        assert_ne!(host.body(), b"PACKAGE OWNED");
    }
}
