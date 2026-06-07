//! Package ingestion: extract a `.zip` into a managed, Conformica-owned
//! temporary workspace, defending against zip-slip path traversal, and report
//! problems as findings (FR-ING-02). The workspace is removed when dropped
//! (package close / app exit); orphans from a crashed run are swept at startup.

use std::fs;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use tempfile::{Builder, TempDir};
use zip::ZipArchive;

use crate::findings::{Finding, Location, Severity};

/// A path-traversal ("zip-slip") entry escaping the package root — fatal.
pub const RULE_ZIP_SLIP: &str = "ING-ZIP-SLIP";
/// The archive could not be opened, read, or extracted.
pub const RULE_ARCHIVE_UNREADABLE: &str = "ING-ARCHIVE-UNREADABLE";

/// Base directory under the system temp dir that holds all Conformica
/// workspaces, so orphans are easy to find and sweep.
fn workspaces_base() -> PathBuf {
    std::env::temp_dir().join("conformica")
}

/// A Conformica-owned temporary workspace holding one package's extracted
/// files. Removed when dropped (package close / app exit).
pub struct Workspace {
    dir: TempDir,
}

impl Workspace {
    /// Create a fresh, uniquely-named workspace under the Conformica base.
    pub fn create() -> io::Result<Self> {
        Self::create_in(&workspaces_base())
    }

    /// Create a workspace under an explicit base (the public [`create`] uses the
    /// Conformica base; tests use an isolated one).
    ///
    /// [`create`]: Workspace::create
    fn create_in(base: &Path) -> io::Result<Self> {
        fs::create_dir_all(base)?;
        let dir = Builder::new().prefix("pkg-").tempdir_in(base)?;
        Ok(Self { dir })
    }

    /// The workspace root directory.
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// Remove leftover workspace directories from prior (possibly crashed) runs.
/// Call once at startup, before any package is loaded — it clears the entire
/// Conformica base, so it must not run while a workspace is live.
pub fn sweep_orphan_workspaces() -> io::Result<()> {
    sweep_in(&workspaces_base())
}

fn sweep_in(base: &Path) -> io::Result<()> {
    if !base.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        if path.is_dir() {
            // Best-effort: a busy/locked orphan shouldn't abort startup.
            let _ = fs::remove_dir_all(&path);
        }
    }
    Ok(())
}

/// Extract a `.zip` into a fresh workspace. Returns the workspace and any
/// non-fatal findings, or a single fatal finding (zip-slip, unreadable
/// archive). The caller keeps the [`Workspace`] alive for the session; dropping
/// it removes the extracted files.
pub fn extract_zip(zip_path: &Path) -> Result<(Workspace, Vec<Finding>), Finding> {
    let file = fs::File::open(zip_path).map_err(|err| {
        archive_finding(format!("could not open archive: {err}"))
            .with_location(Location::file(zip_path.to_string_lossy()))
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| {
        archive_finding(format!("not a readable zip archive: {err}"))
            .with_location(Location::file(zip_path.to_string_lossy()))
    })?;
    let workspace = Workspace::create()
        .map_err(|err| archive_finding(format!("could not create extraction workspace: {err}")))?;
    let findings = extract_entries(&mut archive, workspace.path())?;
    Ok((workspace, findings))
}

/// Write every archive entry under `dest`, rejecting any entry whose name
/// escapes `dest` (zip-slip) with a fatal finding. File contents are streamed,
/// so a large entry never has to fit in memory.
fn extract_entries<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    dest: &Path,
) -> Result<Vec<Finding>, Finding> {
    let findings = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| {
            archive_finding(format!("could not read archive entry #{index}: {err}"))
        })?;

        let raw_name = entry.name().to_owned();
        let is_dir = entry.is_dir();

        // `enclosed_name` returns `None` for names that escape the root (`..`
        // components, absolute paths) — this is the zip-slip defense. Take an
        // owned path so the immutable borrow ends before we read the entry.
        let relative = match entry.enclosed_name() {
            Some(name) => name.to_owned(),
            None => {
                return Err(Finding::new(
                    RULE_ZIP_SLIP,
                    Severity::Error,
                    format!(
                        "archive entry '{raw_name}' escapes the package root (zip-slip); extraction aborted"
                    ),
                )
                .with_location(Location::file(raw_name)));
            }
        };

        let target = dest.join(&relative);
        if is_dir {
            fs::create_dir_all(&target).map_err(|err| write_finding(&raw_name, &err))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|err| write_finding(&raw_name, &err))?;
            }
            let mut out =
                fs::File::create(&target).map_err(|err| write_finding(&raw_name, &err))?;
            io::copy(&mut entry, &mut out).map_err(|err| write_finding(&raw_name, &err))?;
        }
    }
    Ok(findings)
}

fn archive_finding(message: String) -> Finding {
    Finding::new(RULE_ARCHIVE_UNREADABLE, Severity::Error, message)
}

fn write_finding(name: &str, err: &io::Error) -> Finding {
    Finding::new(
        RULE_ARCHIVE_UNREADABLE,
        Severity::Error,
        format!("could not extract entry '{name}': {err}"),
    )
    .with_location(Location::file(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    /// Build an in-memory zip from `(name, bytes)` entries, writing names
    /// verbatim — so a malicious `../` name can be crafted for the zip-slip test.
    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        for (name, bytes) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn archive(bytes: Vec<u8>) -> ZipArchive<Cursor<Vec<u8>>> {
        ZipArchive::new(Cursor::new(bytes)).unwrap()
    }

    #[test]
    fn zip_slip_entry_is_rejected_and_nothing_escapes() {
        let dest = tempfile::tempdir().unwrap();
        let mut zip = archive(zip_bytes(&[("../escaped.txt", b"pwned")]));

        let err =
            extract_entries(&mut zip, dest.path()).expect_err("a zip-slip entry must be rejected");

        assert_eq!(err.rule_id, RULE_ZIP_SLIP);
        assert!(err.message.contains("../escaped.txt"), "names the offender");
        // The traversal target (dest/../escaped.txt) was never written…
        assert!(
            !dest.path().parent().unwrap().join("escaped.txt").exists(),
            "zip-slip target must not be created outside the workspace"
        );
        // …and extraction aborted before writing anything into the workspace.
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 0);
    }

    #[test]
    fn extracts_nested_dirs_and_utf8_names() {
        let dest = tempfile::tempdir().unwrap();
        let mut zip = archive(zip_bytes(&[
            ("docs/readme.txt", b"hello"),
            ("caf\u{e9}/le\u{e7}on.html", b"<html>"),
        ]));

        let findings = extract_entries(&mut zip, dest.path()).expect("clean zip extracts");
        assert!(findings.is_empty());

        assert_eq!(
            fs::read_to_string(dest.path().join("docs/readme.txt")).unwrap(),
            "hello"
        );
        assert!(dest.path().join("caf\u{e9}/le\u{e7}on.html").exists());
    }

    #[test]
    fn workspace_is_created_under_base_and_removed_on_drop() {
        let base = tempfile::tempdir().unwrap();
        let path = {
            let ws = Workspace::create_in(base.path()).unwrap();
            assert!(ws.path().is_dir());
            assert!(ws.path().starts_with(base.path()));
            ws.path().to_path_buf()
        };
        assert!(!path.exists(), "workspace removed when dropped");
    }

    #[test]
    fn sweep_removes_orphan_workspaces() {
        let base = tempfile::tempdir().unwrap();
        let orphan = base.path().join("pkg-orphan");
        fs::create_dir_all(orphan.join("nested")).unwrap();
        fs::write(orphan.join("nested/file.txt"), b"stale").unwrap();

        sweep_in(base.path()).unwrap();

        assert!(!orphan.exists(), "orphan workspace swept");
        assert!(base.path().exists(), "base dir itself remains");
    }
}
