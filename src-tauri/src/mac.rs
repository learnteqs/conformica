//! macOS calls that Tauri has no equivalent for: opening the privacy policy in the
//! browser, and keeping access to recent packages in the App Sandbox.
//!
//! The Mac App Store version runs in the sandbox, where the app may read only the
//! files that the user picks, drops or opens it with, and only until it quits. So the
//! path in the recent list isn't enough to open a package again. macOS gives out a
//! bookmark for that: data that brings the same access back the next time.

use std::path::Path;

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSData, NSString, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions, NSURL,
};

use crate::recent;

const PRIVACY_POLICY: &str = "https://github.com/learnteqs/conformica/blob/main/PRIVACY.md";

/// Open the privacy policy in the user's browser.
pub fn open_privacy_policy() {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(PRIVACY_POLICY)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// Whether the app runs in the App Sandbox, as the Mac App Store version does.
pub fn sandboxed() -> bool {
    std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
}

/// A read-only bookmark for a file the app can read now, as hex. `None` outside the
/// sandbox, or if macOS refuses; the package then has to be picked again next time.
pub fn bookmark(path: &str) -> Option<String> {
    if !sandboxed() {
        return None;
    }
    let data = NSURL::fileURLWithPath(&NSString::from_str(path))
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope
                | NSURLBookmarkCreationOptions::SecurityScopeAllowOnlyReadAccess,
            None,
            None,
        )
        .ok()?;
    Some(to_hex(&data.to_vec()))
}

/// Get back the access to the recent packages, once, when the app starts. It lasts
/// until the app quits. A package that is gone just stays out of reach.
pub fn regain_recent_access(config_dir: &Path) {
    let recent = recent::load(config_dir);
    for bookmark in recent.iter().filter_map(|entry| entry.bookmark.as_deref()) {
        let Some(bytes) = from_hex(bookmark) else {
            continue;
        };
        // SAFETY: a null `is_stale` is allowed, and access is never given up early.
        unsafe {
            if let Ok(url) =
                NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
                    &NSData::with_bytes(&bytes),
                    NSURLBookmarkResolutionOptions::WithSecurityScope,
                    None,
                    std::ptr::null_mut(),
                )
            {
                url.startAccessingSecurityScopedResource();
            }
        }
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips_and_rejects_anything_else() {
        let bytes = [0, 1, 15, 16, 255];
        assert_eq!(from_hex(&to_hex(&bytes)).as_deref(), Some(&bytes[..]));
        for bad in ["0", "0g", "é"] {
            assert_eq!(from_hex(bad), None);
        }
    }

    #[test]
    fn outside_the_sandbox_there_are_no_bookmarks() {
        assert_eq!(bookmark("/bin/ls"), None);
    }
}
