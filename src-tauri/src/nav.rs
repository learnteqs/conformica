//! Navigation guard for the inspector webview (FR-LCH-02b).
//!
//! The content iframe runs untrusted SCO code on a cross-origin scheme. With no
//! iframe `sandbox` attribute (the deliberate 2026-06-08 SPIKE), the Same-Origin
//! Policy does not by itself stop an *activated* cross-origin top-navigation
//! write — a hostile SCO calling `window.top.location = "https://evil"` could
//! replace the whole inspector. A `tauri::plugin` handles that in two steps:
//!
//! 1. **`on_navigation` refuses** every URL but the inspector's own origin, `about:`
//!    and, where the engine makes it necessary, the content origin. The handler gets
//!    only the URL, not the frame. WebView2 (Windows) calls it for top-level
//!    navigations alone, so there the content origin is refused too. WKWebView
//!    (macOS) and WebKitGTK (Linux) also call it for child frames, so there the
//!    content origin MUST be allowed or the inspector's own content iframe (the
//!    wrapper, scorm-again, package files) could not load (Prime Directive 2).
//!    Refusing is not enough on Windows to keep the request in: WebView2 may send a
//!    `GET` while it waits for the answer (Microsoft documents this for
//!    `NavigationStartingEventArgs.Cancel`). So the window also gets a proxy that
//!    doesn't exist (`additionalBrowserArgs` in `tauri.conf.json`), and what WebView2
//!    sends goes nowhere.
//! 2. **`on_page_load` brings the inspector back.** It fires for the top document
//!    only, on every engine. When that document is not the inspector, a course has
//!    replaced it with its own page or a blank one, so the guard navigates back. This
//!    covers what step 1 has to let through.
//!
//! Neither step is what keeps a course page away from the app's commands. Between a
//! course page taking the top frame and the inspector coming back, its scripts can
//! run, and Tauri counts the content origin as the app's own. The inspector key does
//! that job (see `inspector`), whatever page or frame a request comes from.
//!
//! `data:`/`blob:` are deliberately NOT allowed: a navigated-to `data:` top document
//! may not inherit the content CSP's `connect-src`, so allowing it could open
//! an egress path (Prime Directive 3). The cost is that a SCO embedding a
//! `data:`/`blob:` *sub*-frame could render blank on WKWebView/WebKitGTK if the
//! handler intercepts it — an open tension the 3-OS smoke resolves (does the engine
//! route subframe `data:` here at all, and does a `data:` top document escape
//! `connect-src`?).
//!
//! New-window navigations (`window.open`, `target="_blank"`) do NOT pass through
//! this handler; their safety rests on Tauri's default no-new-window behaviour
//! (no `on_new_window` handler is registered, and `scripts/check-config.mjs` refuses
//! the window setting `onNewWindow`). Tauri also fails *open* on a URL
//! it cannot parse — not a concern here, since an unparseable navigation reaches
//! no attacker origin, but noted so the allow-list isn't mistaken for fail-closed.

use tauri::Url;

/// Whether `on_navigation` is also called for child frames, which carry the content
/// iframe's own loads: true on WKWebView and WebKitGTK, false on WebView2.
const HANDLER_SEES_CHILD_FRAMES: bool = !cfg!(windows);

/// Whether `url` is on the inspector's own origin. `dev` is `cfg!(dev)` at the call
/// site — true only when the frontend is actually the Vite dev server
/// (`http://localhost`), which production bundles never use (so a `--debug`
/// production build still denies localhost).
fn is_inspector(url: &Url, dev: bool) -> bool {
    match url.scheme() {
        "tauri" => true,
        // The Windows custom-scheme form and, in a dev build only, the dev server.
        "http" | "https" => {
            url.host_str() == Some("tauri.localhost")
                || (dev && url.host_str() == Some("localhost"))
        }
        _ => false,
    }
}

/// Whether `url` is on the content origin, in either platform form. The host of the
/// custom scheme is unconstrained: no external content is reachable through it.
fn is_content(url: &Url) -> bool {
    match url.scheme() {
        "content" => true,
        "http" | "https" => url.host_str() == Some("content.localhost"),
        _ => false,
    }
}

/// Whether the inspector webview may navigate to `url`. `sees_child_frames` is
/// [`HANDLER_SEES_CHILD_FRAMES`] at the call site.
fn navigation_allowed(url: &Url, dev: bool, sees_child_frames: bool) -> bool {
    // about:blank / about:srcdoc — some engines route iframe init through it, so allow
    // it rather than risk breaking frame creation; if the top frame goes there, the
    // page-load hook brings the inspector back. Everything else is refused: the external http(s) origin a hostile
    // SCO would navigate the top frame to (FR-LCH-02b), and data:/blob: (kept out to
    // preserve the content egress bound — see the module docs).
    is_inspector(url, dev) || url.scheme() == "about" || (sees_child_frames && is_content(url))
}

/// Follows the top document's page loads and says when to bring the inspector back.
#[derive(Default)]
struct TopDocument {
    /// The inspector page as it first loaded, so a return works in a dev build too.
    inspector: Option<Url>,
}

impl TopDocument {
    /// Record that the top document is now `url`. Returns the inspector page to go back
    /// to when something else has taken its place.
    fn loaded(&mut self, url: &Url, dev: bool) -> Option<Url> {
        if !is_inspector(url, dev) {
            return self.inspector.clone();
        }
        self.inspector.get_or_insert_with(|| url.clone());
        None
    }
}

/// The navigation-guard plugin: registers [`navigation_allowed`] as the inspector
/// webview's `on_navigation` handler (returning false cancels the navigation) and
/// [`TopDocument`] on its page loads. The explicit `TauriPlugin<R>` return type pins
/// the plugin's config generic to `()`, which call-site inference cannot.
pub(crate) fn guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    let mut top = TopDocument::default();
    tauri::plugin::Builder::new("conformica-nav-guard")
        .on_navigation(|_webview, url| {
            navigation_allowed(url, cfg!(dev), HANDLER_SEES_CHILD_FRAMES)
        })
        .on_page_load(move |webview, payload| {
            // Called when a document is committed and again when it has loaded; acting on
            // both means a page that interrupts the first return meets a second.
            if let Some(inspector) = top.loaded(payload.url(), cfg!(dev)) {
                // Off this callback: the engine is still inside the load it reports.
                let webview = webview.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = webview.navigate(inspector) {
                        eprintln!("conformica: could not bring the inspector back: {err}");
                    }
                });
            }
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(u: &str) -> Url {
        Url::parse(u).unwrap()
    }

    /// The macOS/Linux case, where the handler also sees the content iframe's loads.
    fn allowed(u: &str, dev: bool) -> bool {
        navigation_allowed(&url(u), dev, true)
    }

    #[test]
    fn refuses_the_content_origin_where_only_the_top_frame_is_seen() {
        // Windows: a content-origin navigation here can only be a course page
        // replacing the inspector.
        for u in [
            "http://content.localhost/index.html",
            "https://content.localhost/index.html",
            "content://localhost/index.html",
        ] {
            assert!(!navigation_allowed(&url(u), false, false), "{u}");
        }
        assert!(navigation_allowed(
            &url("http://tauri.localhost/"),
            false,
            false
        ));
        assert!(navigation_allowed(&url("about:blank"), false, false));
    }

    #[test]
    fn a_course_page_as_the_top_document_sends_the_window_back() {
        for (inspector, course, dev) in [
            (
                "tauri://localhost/",
                "content://localhost/index.html",
                false,
            ),
            (
                "http://tauri.localhost/",
                "http://content.localhost/index.html",
                false,
            ),
            (
                "http://localhost:1420/",
                "content://localhost/index.html",
                true,
            ),
        ] {
            let mut top = TopDocument::default();
            assert_eq!(top.loaded(&url(inspector), dev), None, "normal start");
            assert_eq!(top.loaded(&url(course), dev), Some(url(inspector)));
            // The inspector coming back is an ordinary load, not another return.
            assert_eq!(top.loaded(&url(inspector), dev), None);
            assert_eq!(top.loaded(&url(course), dev), Some(url(inspector)));
            // A blank page would leave the user with an empty window.
            assert_eq!(top.loaded(&url("about:blank"), dev), Some(url(inspector)));
        }
    }

    #[test]
    fn only_the_inspector_origin_is_remembered_as_the_way_back() {
        let mut top = TopDocument::default();
        assert_eq!(top.loaded(&url("about:blank"), false), None);
        assert_eq!(top.loaded(&url("https://evil.example/"), false), None);
        assert_eq!(top.loaded(&url("content://localhost/a.html"), false), None);
        assert_eq!(top.loaded(&url("tauri://localhost/"), false), None);
        assert_eq!(
            top.loaded(&url("content://localhost/a.html"), false),
            Some(url("tauri://localhost/"))
        );
    }

    #[test]
    fn allows_the_production_inspector_and_content_schemes() {
        assert!(allowed("tauri://localhost", false));
        assert!(allowed("tauri://localhost/index.html", false));
        assert!(allowed("content://localhost/index.html", false));
        assert!(allowed(
            "content://localhost/__conformica__/host.html",
            false
        ));
    }

    #[test]
    fn allows_the_windows_localhost_scheme_forms() {
        assert!(allowed("http://tauri.localhost/", false));
        assert!(allowed("http://content.localhost/index.html", false));
        assert!(allowed("https://content.localhost/index.html", false));
    }

    #[test]
    fn allows_about_blank() {
        assert!(allowed("about:blank", false));
    }

    #[test]
    fn allows_the_dev_server_only_in_a_dev_build() {
        assert!(allowed("http://localhost:1420/", true));
        assert!(!allowed("http://localhost:1420/", false));
    }

    #[test]
    fn refuses_external_navigation_the_hostile_top_nav_vector() {
        // The FR-LCH-02b attack: a SCO navigating the top frame to an external,
        // attacker-controlled origin. Refused in dev and prod alike.
        assert!(!allowed("https://evil.example/", false));
        assert!(!allowed("https://evil.example/", true));
        assert!(!allowed("http://evil.example/", false));
        // Look-alike hosts must not slip past the exact host match.
        assert!(!allowed("https://tauri.localhost.evil.example/", false));
        assert!(!allowed("https://content.localhost.evil.example/", false));
        // A subdomain of localhost is not localhost, even in dev.
        assert!(!allowed("http://localhost.evil.example/", true));
    }

    #[test]
    fn refuses_data_blob_and_other_schemes() {
        // data:/blob: are refused deliberately: a navigated-to data: top document
        // may escape the content CSP's connect-src (egress — Prime
        // Directive 3). This can over-block a data:/blob: SUB-frame on WKWebView /
        // WebKitGTK — an open tension the 3-OS smoke resolves (see module docs).
        assert!(!allowed(
            "data:text/html,<script>fetch('https://evil')</script>",
            false
        ));
        assert!(!allowed("blob:content://localhost/uuid", false));
        assert!(!allowed("file:///etc/passwd", false));
        assert!(!allowed("javascript:alert(1)", false));
    }

    #[test]
    fn pins_url_parsing_edge_cases_against_a_crate_bump() {
        // Empirically verified against url 2.5.x; pinned so a future bump can't
        // silently turn the host match into a bypass.
        // Userinfo before "@" is NOT the host (the host is evil.example) -> refused.
        assert!(!allowed("https://tauri.localhost@evil.example/", false));
        assert!(!allowed("https://content.localhost@evil.example/", false));
        // The parser lowercases scheme and host, so case cannot bypass the match.
        assert!(allowed("HTTPS://TAURI.LOCALHOST/", false));
        // A port is not part of host_str(), so it is ignored (still our host).
        assert!(allowed("https://tauri.localhost:8443/", false));
        // The custom schemes intentionally allow any host (app-controlled, no
        // external content reachable through them).
        assert!(allowed("tauri://anything", false));
        assert!(allowed("content://anything/x", false));
    }
}
