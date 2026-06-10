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
//! and cancels everything else.
//!
//! The wry navigation handler fires for the top document AND every child frame
//! and carries no frame information (just the URL — see tauri's plugin docs and
//! the wry navigation delegates), so the content origin MUST be allowed or the
//! inspector's own content iframe (the wrapper, scorm-again, package files)
//! would be blocked from loading (Prime Directive 2). The net effect for the TOP
//! frame is what LCH-02(b) cares about: navigation to an external attacker origin
//! is refused. Navigating the top frame to a `content://` page stays possible —
//! a sandboxed self-DoS (no IPC, no inspector DOM), not an isolation breach, and
//! indistinguishable from a legitimate iframe load without frame info.

use tauri::Url;

/// Whether the inspector webview may navigate to `url`. `dev` is `cfg!(debug_assertions)`
/// at the call site — in a dev/debug build the frontend is the Vite dev server
/// on `http://localhost`, which production builds never use.
pub(crate) fn navigation_allowed(url: &Url, dev: bool) -> bool {
    match url.scheme() {
        // Production inspector + content custom schemes (macOS/Linux).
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
        // Everything else — notably the external http(s) origin a hostile SCO
        // would navigate the top frame to (FR-LCH-02b) — is refused.
        _ => false,
    }
}

/// The navigation-guard plugin: registers [`navigation_allowed`] as the
/// inspector webview's `on_navigation` handler (returning false cancels the
/// navigation). The explicit `TauriPlugin<R>` return type pins the plugin's
/// config generic to `()`, which call-site inference cannot.
pub(crate) fn guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("conformica-nav-guard")
        .on_navigation(|_webview, url| navigation_allowed(url, cfg!(debug_assertions)))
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
    fn refuses_other_schemes() {
        assert!(!allowed("file:///etc/passwd", false));
        assert!(!allowed("data:text/html,<script>alert(1)</script>", false));
        assert!(!allowed("javascript:alert(1)", false));
    }
}
