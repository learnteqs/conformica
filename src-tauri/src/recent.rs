//! Recent packages (FR-ING-07): a small, persisted list of recently-loaded
//! packages — path, identity, format, and last verdict — for one-click reload.
//! **Paths only**: no package content is ever copied here (it stays in the temp
//! workspace). Persisted as JSON in the app config dir; a missing or corrupt file
//! is non-fatal (treated as an empty list). The store functions take the directory
//! so they are unit-testable without the Tauri app.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How many recent packages to keep.
const MAX_RECENT: usize = 10;
const FILE: &str = "recent.json";

/// One recent package: just enough to display it and reload it by path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentPackage {
    /// Absolute filesystem path — the only thing needed to reload (no content).
    pub path: String,
    pub name: String,
    /// Detected format label (e.g. "SCORM 2004 4th Edition"), if known.
    #[serde(default)]
    pub label: Option<String>,
    /// The verdict tier when last opened (e.g. "conformant-with-warnings").
    #[serde(default)]
    pub verdict: Option<String>,
    /// Mac App Store version only: what macOS needs to let the app read the file again
    /// after a restart (see `mac`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<String>,
}

fn store_path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Generous cap for a 10-entry, path-only list — bounds memory even if the file is
/// tampered with externally (it's app-owned, so this is defense-in-depth, matching
/// the capped-read convention in `read_manifest_capped`).
const MAX_BYTES: u64 = 1024 * 1024;

/// The recent list, newest first. Empty when the file is absent, over-size, or
/// unreadable — all non-fatal.
pub fn load(dir: &Path) -> Vec<RecentPackage> {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(store_path(dir)) else {
        return Vec::new();
    };
    let mut buf = String::new();
    if file.take(MAX_BYTES + 1).read_to_string(&mut buf).is_err() || buf.len() as u64 > MAX_BYTES {
        return Vec::new();
    }
    serde_json::from_str(&buf).unwrap_or_default()
}

/// Record a package at the front of the list (de-duplicated by path), capped, and
/// persisted. Returns the new list. A write failure is non-fatal — the in-memory
/// list is still returned so the UI stays correct for this run.
pub fn record(dir: &Path, entry: RecentPackage) -> Vec<RecentPackage> {
    let mut list = load(dir);
    list.retain(|e| e.path != entry.path);
    list.insert(0, entry);
    list.truncate(MAX_RECENT);
    let _ = std::fs::create_dir_all(dir);
    if let Ok(json) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(store_path(dir), json);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str) -> RecentPackage {
        RecentPackage {
            path: path.to_string(),
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            label: Some("SCORM 1.2".to_string()),
            verdict: Some("conformant".to_string()),
            bookmark: None,
        }
    }

    #[test]
    fn missing_file_is_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_empty());
    }

    #[test]
    fn record_persists_newest_first_and_dedupes_by_path() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path(), entry("/a.zip"));
        record(dir.path(), entry("/b.zip"));
        record(dir.path(), entry("/a.zip")); // re-open A → moves to front, no dup

        let list = load(dir.path()); // re-read from disk: persistence verified
        assert_eq!(
            list.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            vec!["/a.zip", "/b.zip"]
        );
    }

    #[test]
    fn record_caps_the_list() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..(MAX_RECENT + 5) {
            record(dir.path(), entry(&format!("/p{i}.zip")));
        }
        assert_eq!(load(dir.path()).len(), MAX_RECENT);
    }

    #[test]
    fn a_corrupt_file_is_treated_as_empty_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(store_path(dir.path()), b"{not valid json").unwrap();
        assert!(load(dir.path()).is_empty());
    }
}
