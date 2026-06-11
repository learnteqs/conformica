//! Navigation guard for the inspector webview (FR-LCH-02b, defense-in-depth).
//!
//! The content iframe runs untrusted SCO code on a cross-origin scheme. With no
//! iframe `sandbox` attribute (the deliberate 2026-06-08 SPIKE), the Same-Origin
//! Policy does not by itself stop an *activated* cross-origin top-navigation
//! write — a hostile SCO calling `window.top.location = "https://evil"` could
//! replace the whole inspector (the gap the 2026-06-10 isolation audit found the
//! hostile fixture never actually exercised). This guard refuses such a
//! navigation at the webview layer: a `tauri::plugin` `on_navigation` handler
//! that allows only the inspector's own origin, the content origin, and `about:`,
//! and cancels everything else (returning false vetoes the navigation).
//!
//! The handler carries no frame information, just the URL. It fires for the top
//! document on every engine; on WKWebView (macOS) and WebKitGTK (Linux) it also
//! fires for child-frame navigations, while WebView2 (Windows) routes only
//! top-level navigations here. So where the handler *does* see subframes, the
//! content origin MUST be allowed or the inspector's own content iframe (the
//! wrapper, scorm-again, package files) would be blocked from loading (Prime
//! Directive 2). The net effect for the TOP frame is what LCH-02(b) cares about:
//! navigation to an external attacker origin is refused. Two consequences of
//! having no frame information:
//!   - Navigating the top frame to a `content://` page stays possible — cross-
//!     origin to the inspector (no DOM read). Whether a top document on the
//!     content origin also has no IPC is assumed on the same grounds as the
//!     cross-origin child frame but is not separately proven; the 3-OS smoke
//!     confirms it. Either way a sandboxed self-DoS, not an isolation breach.
//!   - `data:`/`blob:` are deliberately NOT allowed: a navigated-to `data:` top
//!     document may not inherit the content CSP's `connect-src 'none'`, so
//!     allowing it could open an egress path (Prime Directive 3). The cost is
//!     that a SCO embedding a `data:`/`blob:` *sub*-frame could render blank on
//!     WKWebView/WebKitGTK if the handler intercepts it — an open tension the
//!     3-OS smoke resolves (does the engine route subframe `data:` here at all,
//!     and does a `data:` top document escape `connect-src`?).
//!
//! New-window navigations (`window.open`, `target="_blank"`) do NOT pass through
//! this handler; their safety rests on Tauri's default no-new-window behaviour
//! (no `on_new_window` handler is registered). Tauri also fails *open* on a URL
//! it cannot parse — not a concern here, since an unparseable navigation reaches
//! no attacker origin, but noted so the allow-list isn't mistaken for fail-closed.

use tauri::Url;

/// Whether the inspector webview may navigate to `url`. `dev` is `cfg!(dev)` at
/// the call site — true only when the frontend is actually the Vite dev server
/// (`http://localhost`), which production bundles never use (so a `--debug`
/// production build still denies localhost).
pub(crate) fn navigation_allowed(url: &Url, dev: bool) -> bool {
    match url.scheme() {
        // Production inspector + content custom schemes (macOS/Linux). These are
        // app-controlled schemes; the host is unconstrained because no external
        // content is reachable through them.
        "tauri" | "content" => true,
        // about:blank / about:srcdoc — a hostile top-nav here only blanks the
        // app (recoverable), and some engines route iframe init through it, so
        // allow it rather than risk breaking frame creation.
        "about" => true,
        // Windows custom-scheme form (http(s)://{tauri,content}.localhost) and,
        // in a dev build only, the Vite dev server (http://localhost:PORT).
        "http" | "https" => {
            matches!(
                url.host_str(),
                Some("tauri.localhost") | Some("content.localhost")
            ) || (dev && url.host_str() == Some("localhost"))
        }
        // Everything else is refused: the external http(s) origin a hostile SCO
        // would navigate the top frame to (FR-LCH-02b), and data:/blob: (kept out
        // to preserve the content egress bound — see the module docs).
        _ => false,
    }
}

/// The navigation-guard plugin: registers [`navigation_allowed`] as the
/// inspector webview's `on_navigation` handler (returning false cancels the
/// navigation). The explicit `TauriPlugin<R>` return type pins the plugin's
/// config generic to `()`, which call-site inference cannot.
pub(crate) fn guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("conformica-nav-guard")
        .on_navigation(|_webview, url| navigation_allowed(url, cfg!(dev)))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(u: &str, dev: bool) -> bool {
        navigation_allowed(&Url::parse(u).unwrap(), dev)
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
        // may escape the content CSP's connect-src 'none' (egress — Prime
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
