//! Only the inspector page may call the app's commands (FR-LCH-02a).
//!
//! Tauri decides whether a command is allowed by window and origin, and neither
//! tells the inspector from a course page here:
//!   - it treats every custom scheme the app registers as the app's own, so a page
//!     on the `content` scheme counts as local, and no capability can exclude it;
//!   - it gives its command bridge to whatever document the main frame shows, and on
//!     WebView2 to the frames inside that document as well.
//!
//! So the app adds its own check. The inspector claims a random key when it starts,
//! before any package is open, and sends it as a header with every command. Handing
//! the key out ends when the first package load begins, and every command without it
//! is refused. The inspector keeps the key in its own origin's memory and session
//! storage, which a page on the content origin cannot read. The check holds no matter
//! which frame or window a request comes from, so it doesn't rest on how an engine
//! reports that.
//!
//! Plugin commands (dialogs, events) don't pass through here: Tauri routes them past
//! the app's handler. `capabilities/default.json` keeps those to the few the inspector
//! uses, none of which reads or writes a file.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::ipc::Invoke;
use tauri::Runtime;

/// The header the inspector sends its key in. Mirrored by `src/lib/ipc.ts`.
const KEY_HEADER: &str = "x-conformica-inspector";

/// The one command that works without the key, because it hands the key out.
const CLAIM_COMMAND: &str = "claim_inspector_key";

/// The inspector's key for this run of the app.
pub struct InspectorKey {
    key: String,
    sealed: AtomicBool,
}

impl InspectorKey {
    /// A fresh 256-bit key from the operating system's random source.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self {
            key: bytes.iter().map(|b| format!("{b:02x}")).collect(),
            sealed: AtomicBool::new(false),
        })
    }

    /// The key, while no package has been opened in this run; `None` afterwards.
    pub fn claim(&self) -> Option<String> {
        (!self.sealed.load(Ordering::SeqCst)).then(|| self.key.clone())
    }

    /// Stop handing the key out. Called before a package's files can be served, so no
    /// course page ever runs while [`claim`](Self::claim) still answers.
    pub fn seal(&self) {
        self.sealed.store(true, Ordering::SeqCst);
    }

    fn admits(&self, command: &str, presented: Option<&[u8]>) -> bool {
        command == CLAIM_COMMAND || presented == Some(self.key.as_bytes())
    }
}

/// Wrap the app's command handler so it only runs for the inspector. A request
/// without the key is rejected and never reaches a command.
pub fn guard<R: Runtime>(
    key: Arc<InspectorKey>,
    commands: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let message = &invoke.message;
        let presented = message.headers().get(KEY_HEADER).map(|v| v.as_bytes());
        if key.admits(message.command(), presented) {
            return commands(invoke);
        }
        invoke.resolver.reject(
            "refused: this request did not come from the Conformica window. \
             If you see this in the app itself, please restart it.",
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_or_the_claim_is_admitted() {
        let key = InspectorKey::generate().unwrap();
        let real = key.claim().unwrap();
        assert!(key.admits("save_report", Some(real.as_bytes())));
        assert!(!key.admits("save_report", None));
        assert!(!key.admits("save_report", Some(b"")));
        assert!(!key.admits("save_report", Some(&real.as_bytes()[1..])));
        assert!(!key.admits("save_report", Some(b"guess")));
        assert!(key.admits(CLAIM_COMMAND, None));
    }

    #[test]
    fn the_key_is_random_and_not_handed_out_once_sealed() {
        let key = InspectorKey::generate().unwrap();
        let claimed = key.claim().unwrap();
        assert_eq!(claimed.len(), 64);
        // The inspector may ask twice before a package is open (a dev-mode reload).
        assert_eq!(key.claim(), Some(claimed.clone()));
        assert_ne!(InspectorKey::generate().unwrap().claim(), Some(claimed));
        key.seal();
        assert_eq!(key.claim(), None);
    }
}
