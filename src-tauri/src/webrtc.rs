//! Keeps WebRTC away from course content on macOS (FR-APP-03).
//!
//! No content security policy covers WebRTC. On Windows the content server's
//! `Connection-Allowlist` header does (`content.rs`), and WebKitGTK has WebRTC off by
//! default. WebKit on macOS has neither, so this plugin does two things there:
//!
//! 1. **It turns WebRTC off in WebKit's preferences.** `RTCPeerConnection` is then
//!    missing from every frame. The preference is not in Apple's public headers, so the
//!    Mac App Store version is built without this step (feature `mac-app-store`).
//! 2. **It deletes the constructor in every page and frame** before their own scripts
//!    run. That is all the Mac App Store version has: the weaker of the two, because it is
//!    a script and not the engine that takes WebRTC away.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Wry;

const DELETE_CONSTRUCTORS: &str =
    "delete window.RTCPeerConnection; delete window.webkitRTCPeerConnection;";

pub fn off() -> TauriPlugin<Wry> {
    let plugin =
        Builder::new("conformica-no-webrtc").js_init_script_on_all_frames(DELETE_CONSTRUCTORS);
    #[cfg(not(feature = "mac-app-store"))]
    let plugin = plugin.on_webview_ready(|webview| {
        let turned_off = webview.with_webview(|webview| {
            if !turn_off(&webview) {
                eprintln!("conformica: this macOS doesn't let the app turn WebRTC off");
            }
        });
        if let Err(err) = turned_off {
            eprintln!("conformica: could not turn WebRTC off: {err}");
        }
    });
    plugin.build()
}

/// Turn the preference off, and return whether WebKit knows it.
#[cfg(not(feature = "mac-app-store"))]
fn turn_off(webview: &tauri::webview::PlatformWebview) -> bool {
    use std::panic::AssertUnwindSafe;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{exception, msg_send};
    use objc2_foundation::{ns_string, NSNumber, NSObject, NSObjectNSKeyValueCoding};

    // SAFETY: `inner` is the live WKWebView, on the main thread; both properties are
    // public and never null. An unknown key raises, which `catch` turns into an error.
    unsafe {
        let webview = &*webview.inner().cast::<AnyObject>();
        let configuration: Retained<AnyObject> = msg_send![webview, configuration];
        let preferences: Retained<NSObject> = msg_send![&*configuration, preferences];
        exception::catch(AssertUnwindSafe(|| {
            preferences.setValue_forKey(
                Some(&NSNumber::numberWithBool(false)),
                ns_string!("peerConnectionEnabled"),
            );
        }))
        .is_ok()
    }
}
