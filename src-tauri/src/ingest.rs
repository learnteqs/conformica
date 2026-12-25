//! Package ingestion: extract a `.zip` into a managed, Conformica-owned
//! temporary workspace, defending against zip-slip path traversal, and report
//! problems as findings (FR-ING-02). The workspace is removed when dropped
//! (package close / app exit); orphans from a crashed run are swept at startup.

// The fatal-error paths here return a single rich `Finding` by value. That is
// fine on these cold paths; heap-boxing it (clippy::result_large_err) would only
// add noise.
#![allow(clippy::result_large_err)]

use std::fs;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tempfile::{Builder, TempDir};
use zip::ZipArchive;

use crate::findings::{Finding, Location, Severity};
use crate::xmltext;

/// A path-traversal ("zip-slip") entry escaping the package root — fatal.
pub const RULE_ZIP_SLIP: &str = "ING-ZIP-SLIP";
/// The archive could not be opened or read (an I/O / environment error).
pub const RULE_ARCHIVE_UNREADABLE: &str = "ING-ARCHIVE-UNREADABLE";
/// The archive is corrupt or truncated.
pub const RULE_ARCHIVE_CORRUPT: &str = "ING-ARCHIVE-CORRUPT";
/// The archive is password-protected / encrypted and cannot be inspected.
pub const RULE_ARCHIVE_ENCRYPTED: &str = "ING-ARCHIVE-ENCRYPTED";
/// A specific entry's data could not be read (corrupt entry).
pub const RULE_ENTRY_UNREADABLE: &str = "ING-ENTRY-UNREADABLE";
/// The archive expands beyond the extraction limit (decompression bomb).
pub const RULE_ARCHIVE_TOO_LARGE: &str = "ING-ARCHIVE-TOO-LARGE";
/// The package file could not be hashed for its identity (FR-SES-03).
pub const RULE_HASH_UNREADABLE: &str = "ING-HASH-UNREADABLE";
/// `imsmanifest.xml` is present but could not be read as UTF-8 or UTF-16 text.
pub const RULE_FORMAT_MANIFEST_UNREADABLE: &str = "ING-FORMAT-MANIFEST-UNREADABLE";

/// Output ceiling for one extraction. A declared `uncompressed_size` cannot be
/// trusted, so we cap the bytes actually written; 4 GiB comfortably exceeds the
/// 2 GB packages FR-ING-02 must handle.
const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Cap on entry count — defends against archives with millions of tiny entries.
const MAX_ENTRIES: usize = 100_000;
/// Cap on a single entry's name length and path depth. The byte/entry caps bound
/// file CONTENT and entry COUNT but not the directory-creation work one name can
/// force: an entry named `a/` repeated tens of thousands of times would issue that
/// many `mkdir`s for a few bytes of content. Real package paths are short and
/// shallow; these are generous (Prime Directive 2).
const MAX_ENTRY_NAME_BYTES: usize = 4096;
const MAX_PATH_SEGMENTS: usize = 64;
/// How much of `imsmanifest.xml` format detection reads into memory.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// Base directory under the system temp dir that holds all Conformica
/// workspaces, so orphans are easy to find and sweep.
fn workspaces_base() -> PathBuf {
    std::env::temp_dir().join("conformica")
}

/// A Conformica-owned temporary workspace holding one package's extracted
/// files. Removed when dropped (package close / app exit).
#[derive(Debug)]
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

/// The sign that a running Conformica may have workspaces open: a shared lock on a file
/// in the base, which the system releases when the process ends, also after a crash.
/// Keep it for as long as the app runs.
#[derive(Debug)]
pub struct WorkspacesInUse {
    _lock: fs::File,
}

/// Remove leftover workspace directories from prior (possibly crashed) runs, unless
/// another Conformica is running: the sweep clears the entire base, and one of those
/// workspaces may be its open package. Call once at startup, before any package is
/// loaded, and keep the result.
pub fn sweep_orphan_workspaces() -> io::Result<WorkspacesInUse> {
    sweep_unless_in_use(&workspaces_base())
}

fn sweep_unless_in_use(base: &Path) -> io::Result<WorkspacesInUse> {
    fs::create_dir_all(base)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(base.join("in-use.lock"))?;
    // Only a process with no company can lock the file for itself alone.
    if lock.try_lock().is_ok() {
        let _ = sweep_in(base);
        lock.unlock()?;
    }
    lock.lock_shared()?;
    Ok(WorkspacesInUse { _lock: lock })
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
        classify_archive_error(&err).with_location(Location::file(zip_path.to_string_lossy()))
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
    extract_entries_bounded(archive, dest, MAX_TOTAL_BYTES, MAX_ENTRIES)
}

fn extract_entries_bounded<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    dest: &Path,
    max_total_bytes: u64,
    max_entries: usize,
) -> Result<Vec<Finding>, Finding> {
    if archive.len() > max_entries {
        return Err(Finding::new(
            RULE_ARCHIVE_TOO_LARGE,
            Severity::Error,
            format!(
                "archive declares {} entries, over the {max_entries} limit; extraction aborted",
                archive.len()
            ),
        ));
    }

    let findings = Vec::new();
    let mut written: u64 = 0;
    for index in 0..archive.len() {
        // Detect encryption without attempting decryption (we hold no password).
        {
            let raw = archive
                .by_index_raw(index)
                .map_err(|err| classify_archive_error(&err))?;
            if raw.encrypted() {
                let name = String::from_utf8_lossy(raw.name_raw()).into_owned();
                return Err(Finding::new(
                    RULE_ARCHIVE_ENCRYPTED,
                    Severity::Error,
                    format!(
                        "archive entry '{name}' is encrypted/password-protected and cannot be inspected"
                    ),
                )
                .with_location(Location::file(name)));
            }
        }

        let mut entry = archive
            .by_index(index)
            .map_err(|err| classify_archive_error(&err))?;

        // zip 9 decodes names fallibly (UTF-8, else CP437). Surface a failure as an
        // archive finding — letting it reach `enclosed_name` (which yields `None`)
        // would misreport an undecodable name as zip-slip.
        let raw_name = entry
            .name()
            .map_err(|err| classify_archive_error(&err))?
            .into_owned();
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

        // Reject a pathologically long or deep name before materializing its
        // directory tree — bounds the per-entry mkdir work the byte/entry caps
        // don't (one deep name = tens of thousands of mkdirs).
        if relative.as_os_str().len() > MAX_ENTRY_NAME_BYTES
            || relative.components().count() > MAX_PATH_SEGMENTS
        {
            return Err(Finding::new(
                RULE_ARCHIVE_TOO_LARGE,
                Severity::Error,
                format!(
                    "archive entry '{raw_name}' has a name longer than {MAX_ENTRY_NAME_BYTES} bytes or deeper than {MAX_PATH_SEGMENTS} path segments; extraction aborted"
                ),
            )
            .with_location(Location::file(raw_name)));
        }

        let target = dest.join(&relative);
        if is_dir {
            fs::create_dir_all(&target).map_err(|err| write_finding(&raw_name, &err))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|err| write_finding(&raw_name, &err))?;
            }
            let mut out =
                fs::File::create(&target).map_err(|err| write_finding(&raw_name, &err))?;
            // A declared size cannot be trusted, so cap the bytes actually
            // written; read one past the budget to detect an overflow.
            let budget = max_total_bytes - written;
            let copied = io::copy(&mut (&mut entry).take(budget + 1), &mut out)
                .map_err(|err| entry_unreadable_finding(&raw_name, &err))?;
            if copied > budget {
                return Err(Finding::new(
                    RULE_ARCHIVE_TOO_LARGE,
                    Severity::Error,
                    format!(
                        "archive expands past the {max_total_bytes}-byte extraction limit (decompression bomb?); aborted at entry '{raw_name}'"
                    ),
                )
                .with_location(Location::file(raw_name)));
            }
            written += copied;
        }
    }
    Ok(findings)
}

/// Read up to `cap` bytes of an XML file as text, in UTF-8 or UTF-16 (see
/// `xmltext`). Fails on an I/O error or bytes that aren't text in the encoding
/// they tell, so the caller can report it rather than silently treating the file
/// as empty. A character cut off by the cap is dropped, not an error.
fn read_xml_capped(path: &Path, cap: u64) -> Result<String, String> {
    let mut buf = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(cap + 1).read_to_end(&mut buf))
        .map_err(|err| err.to_string())?;
    let complete = buf.len() as u64 <= cap;
    buf.truncate(cap as usize);
    xmltext::decode(&buf, complete).map(|xml| xml.text)
}

fn archive_finding(message: String) -> Finding {
    Finding::new(RULE_ARCHIVE_UNREADABLE, Severity::Error, message)
}

fn write_finding(name: &str, err: &io::Error) -> Finding {
    Finding::new(
        RULE_ARCHIVE_UNREADABLE,
        Severity::Error,
        format!("could not write entry '{name}' to the workspace: {err}"),
    )
    .with_location(Location::file(name))
}

/// Classify an error from opening or reading a zip into a distinct finding:
/// password-protected, corrupt/truncated, or a plain I/O failure.
fn classify_archive_error(err: &zip::result::ZipError) -> Finding {
    use zip::result::ZipError;

    let lower = err.to_string().to_ascii_lowercase();
    let (rule, summary) = if lower.contains("password") || lower.contains("encrypt") {
        (
            RULE_ARCHIVE_ENCRYPTED,
            "archive is password-protected and cannot be inspected",
        )
    } else if matches!(err, ZipError::Io(io_err) if io_err.kind() != io::ErrorKind::UnexpectedEof) {
        (RULE_ARCHIVE_UNREADABLE, "archive could not be read")
    } else {
        // InvalidArchive, unsupported, or a truncating EOF.
        (RULE_ARCHIVE_CORRUPT, "archive is corrupt or truncated")
    };
    Finding::new(rule, Severity::Error, format!("{summary}: {err}"))
}

fn entry_unreadable_finding(name: &str, err: &io::Error) -> Finding {
    Finding::new(
        RULE_ENTRY_UNREADABLE,
        Severity::Error,
        format!("archive entry '{name}' could not be read (corrupt data): {err}"),
    )
    .with_location(Location::file(name))
}

// ---- Package identity (FR-SES-03) -------------------------------------------

/// Compute the lowercase-hex SHA-256 of a file, read in a streaming fashion so
/// large packages needn't fit in memory. For a `.zip` package this is the
/// package identity recorded at load (FR-SES-03); it matches an independent
/// `sha256sum` of the same file.
pub fn file_sha256(path: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};

    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

// ---- Format detection (FR-ING-03) -------------------------------------------

/// No descriptor at the package root matched a known format.
pub const RULE_FORMAT_UNRECOGNIZED: &str = "ING-FORMAT-UNRECOGNIZED";
/// A known format was recognized but is not implemented in the current phase.
pub const RULE_FORMAT_UNSUPPORTED: &str = "ING-FORMAT-UNSUPPORTED";

/// The e-learning spec a package targets, detected from its descriptor files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "spec")]
pub enum Format {
    /// SCORM / IMS Content Packaging (`imsmanifest.xml`).
    Scorm { version: ScormVersion },
    /// cmi5 (`cmi5.xml`).
    Cmi5,
    /// xAPI Tin Can bundle (`tincan.xml`).
    Xapi,
    /// AICC (`.crs`/`.des`/`.au`/`.cst` structure files).
    Aicc,
}

/// SCORM version, derived from `schemaversion` / namespaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScormVersion {
    V12,
    V2004 {
        edition: Option<String>,
    },
    /// `imsmanifest.xml` is present but the version could not be determined.
    Unknown,
}

impl Format {
    /// Whether this format is implemented in the current phase (Phase 1: SCORM).
    pub fn supported(&self) -> bool {
        matches!(self, Format::Scorm { .. })
    }

    /// Human label for the inspector header / report.
    pub fn label(&self) -> String {
        match self {
            Format::Scorm { version } => match version {
                ScormVersion::V12 => "SCORM 1.2".to_string(),
                ScormVersion::V2004 { edition: Some(ed) } => format!("SCORM 2004 {ed}"),
                ScormVersion::V2004 { edition: None } => "SCORM 2004".to_string(),
                ScormVersion::Unknown => "SCORM (unknown version)".to_string(),
            },
            Format::Cmi5 => "cmi5".to_string(),
            Format::Xapi => "xAPI (Tin Can)".to_string(),
            Format::Aicc => "AICC".to_string(),
        }
    }
}

/// Detect the package format from descriptor files at the extracted root.
/// Returns the detected format (if any) plus findings: a "not recognized" error
/// when nothing matches, or a "recognized, not yet supported" warning for a
/// format outside the current phase.
///
/// Phase 1 gives SCORM precedence when several descriptors are co-present;
/// prompting the user to choose between them is FR-ING-04 (Phase 2).
pub fn detect_format(root: &Path) -> (Option<Format>, Vec<Finding>) {
    let mut findings = Vec::new();

    let format = if root.join("imsmanifest.xml").is_file() {
        match read_xml_capped(&root.join("imsmanifest.xml"), MAX_MANIFEST_BYTES) {
            Ok(manifest) => Some(Format::Scorm {
                version: detect_scorm_version(&manifest),
            }),
            Err(err) => {
                findings.push(
                    Finding::new(
                        RULE_FORMAT_MANIFEST_UNREADABLE,
                        Severity::Warning,
                        format!(
                            "imsmanifest.xml is present but could not be read as text: {err}. Conformica reads manifests in UTF-8 and UTF-16, the two encodings XML requires every parser to read"
                        ),
                    )
                    .with_location(Location::file("imsmanifest.xml")),
                );
                Some(Format::Scorm {
                    version: ScormVersion::Unknown,
                })
            }
        }
    } else if root.join("cmi5.xml").is_file() {
        Some(Format::Cmi5)
    } else if root.join("tincan.xml").is_file() {
        Some(Format::Xapi)
    } else if has_aicc_files(root) {
        Some(Format::Aicc)
    } else {
        None
    };

    match &format {
        None => findings.push(Finding::new(
            RULE_FORMAT_UNRECOGNIZED,
            Severity::Error,
            "no recognized descriptor at the package root — looked for \
             imsmanifest.xml (SCORM), cmi5.xml (cmi5), tincan.xml (xAPI), \
             and .crs/.des/.au/.cst (AICC)",
        )),
        Some(format) if !format.supported() => findings.push(Finding::new(
            RULE_FORMAT_UNSUPPORTED,
            Severity::Warning,
            format!(
                "recognized {} package, but it is not yet supported (Phase 1 supports SCORM 1.2 and 2004)",
                format.label()
            ),
        )),
        Some(_) => {}
    }

    (format, findings)
}

fn has_aicc_files(root: &Path) -> bool {
    // AICC ships a set of structure files sharing a course base name; the
    // presence of any core extension at the root is the detection signal.
    let exts = ["crs", "des", "au", "cst"];
    let Ok(entries) = fs::read_dir(root) else {
        return false;
    };
    for entry in entries.flatten() {
        if let Some(ext) = entry.path().extension().and_then(|e| e.to_str()) {
            let ext = ext.to_ascii_lowercase();
            if exts.contains(&ext.as_str()) {
                return true;
            }
        }
    }
    false
}

pub fn detect_scorm_version(manifest: &str) -> ScormVersion {
    if let Some(value) = extract_schemaversion(manifest) {
        let value = value.trim();
        if value == "1.2" {
            return ScormVersion::V12;
        }
        if value.contains("2004") {
            return ScormVersion::V2004 {
                edition: extract_edition(value),
            };
        }
        if value.eq_ignore_ascii_case("CAM 1.3") {
            return ScormVersion::V2004 { edition: None };
        }
    }
    // Fall back to namespace signals when `schemaversion` is absent/unexpected.
    if manifest.contains("adlcp_rootv1p2") {
        return ScormVersion::V12;
    }
    if manifest.contains("adlcp_v1p3") || manifest.contains("imsss") || manifest.contains("2004") {
        return ScormVersion::V2004 {
            edition: extract_edition(manifest),
        };
    }
    ScormVersion::Unknown
}

/// Extract the text of the first `<schemaversion>…</schemaversion>` element.
/// A light scan only; full manifest parsing lives in `manifest.rs` (FR-VAL-01).
fn extract_schemaversion(manifest: &str) -> Option<String> {
    let lower = manifest.to_ascii_lowercase();
    let open = lower.find("<schemaversion")?;
    let value_start = lower[open..].find('>')? + open + 1;
    let value_end = lower[value_start..].find("</schemaversion")? + value_start;
    Some(manifest[value_start..value_end].trim().to_string())
}

fn extract_edition(text: &str) -> Option<String> {
    ["1st Edition", "2nd Edition", "3rd Edition", "4th Edition"]
        .into_iter()
        .find(|edition| text.contains(*edition))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    // ---- format detection (FR-ING-03) ----

    fn dir_with(files: &[(&str, &str)]) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            fs::write(dir.path().join(name), body).unwrap();
        }
        dir
    }

    #[test]
    fn detects_scorm_12_from_schemaversion() {
        let dir = dir_with(&[(
            "imsmanifest.xml",
            "<manifest><metadata><schemaversion>1.2</schemaversion></metadata></manifest>",
        )]);
        let (format, findings) = detect_format(dir.path());
        assert_eq!(
            format,
            Some(Format::Scorm {
                version: ScormVersion::V12
            })
        );
        assert!(format.as_ref().unwrap().supported());
        assert!(findings.is_empty());
        assert_eq!(format.unwrap().label(), "SCORM 1.2");
    }

    #[test]
    fn detects_scorm_2004_edition() {
        let dir = dir_with(&[(
            "imsmanifest.xml",
            "<manifest><schemaversion>2004 4th Edition</schemaversion></manifest>",
        )]);
        let (format, findings) = detect_format(dir.path());
        assert_eq!(
            format,
            Some(Format::Scorm {
                version: ScormVersion::V2004 {
                    edition: Some("4th Edition".into())
                }
            })
        );
        assert_eq!(format.unwrap().label(), "SCORM 2004 4th Edition");
        assert!(findings.is_empty());
    }

    #[test]
    fn unknown_format_lists_what_was_looked_for() {
        let dir = dir_with(&[("notes.txt", "nothing useful")]);
        let (format, findings) = detect_format(dir.path());
        assert!(format.is_none());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_FORMAT_UNRECOGNIZED);
        assert_eq!(findings[0].severity, Severity::Error);
        for needle in ["imsmanifest.xml", "cmi5.xml", "tincan.xml", ".crs"] {
            assert!(findings[0].message.contains(needle), "lists {needle}");
        }
    }

    #[test]
    fn cmi5_is_recognized_but_not_yet_supported() {
        let dir = dir_with(&[("cmi5.xml", "<courseStructure/>")]);
        let (format, findings) = detect_format(dir.path());
        assert_eq!(format, Some(Format::Cmi5));
        assert!(!format.unwrap().supported());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_FORMAT_UNSUPPORTED);
        assert_eq!(findings[0].severity, Severity::Warning);
    }

    #[test]
    fn xapi_is_recognized_but_not_yet_supported() {
        let dir = dir_with(&[("tincan.xml", "<tincan/>")]);
        let (format, findings) = detect_format(dir.path());
        assert_eq!(format, Some(Format::Xapi));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_FORMAT_UNSUPPORTED);
    }

    #[test]
    fn aicc_is_recognized_but_not_yet_supported() {
        let dir = dir_with(&[("course.crs", "[Course]\n"), ("course.au", "")]);
        let (format, findings) = detect_format(dir.path());
        assert_eq!(format, Some(Format::Aicc));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_FORMAT_UNSUPPORTED);
    }

    #[test]
    fn scorm_takes_precedence_over_co_present_descriptors() {
        // Phase 1 prefers SCORM; multi-descriptor prompting is FR-ING-04 (Phase 2).
        let dir = dir_with(&[
            (
                "imsmanifest.xml",
                "<manifest><schemaversion>1.2</schemaversion></manifest>",
            ),
            ("cmi5.xml", "<courseStructure/>"),
        ]);
        let (format, _) = detect_format(dir.path());
        assert!(matches!(format, Some(Format::Scorm { .. })));
    }

    #[test]
    fn file_sha256_matches_known_vector() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data");
        fs::write(&path, b"abc").unwrap();
        // The well-known SHA-256 of "abc" — an independent check (FR-SES-03).
        assert_eq!(
            file_sha256(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    // ---- ingestion errors (FR-ING-05) ----

    fn stored_zip(name: &str, data: &[u8]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer.start_file(name, options).unwrap();
        writer.write_all(data).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn truncated_zip_is_a_corrupt_finding() {
        let mut bytes = zip_bytes(&[("a.txt", b"hello world, some content here")]);
        bytes.truncate(bytes.len() / 2); // chop off the central directory
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("truncated.zip");
        fs::write(&path, &bytes).unwrap();

        let err = extract_zip(&path).expect_err("truncated zip must fail");
        assert_eq!(err.rule_id, RULE_ARCHIVE_CORRUPT);
    }

    #[test]
    fn encrypted_zip_is_an_encrypted_finding() {
        let fixture = crate::testsupport::fixtures_root().join("malformed/encrypted.zip");
        let err = extract_zip(&fixture).expect_err("encrypted zip must fail");
        assert_eq!(err.rule_id, RULE_ARCHIVE_ENCRYPTED);
    }

    #[test]
    fn corrupt_entry_data_is_an_entry_unreadable_finding() {
        // A stored entry whose first data byte is flipped → CRC mismatch on read.
        let name = "note.txt";
        let mut bytes = stored_zip(name, b"GOODDATA");
        let data_offset = 30 + name.len(); // local header (30) + file name
        bytes[data_offset] ^= 0xFF;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt-entry.zip");
        fs::write(&path, &bytes).unwrap();

        let err = extract_zip(&path).expect_err("corrupt entry must fail");
        assert_eq!(err.rule_id, RULE_ENTRY_UNREADABLE);
    }

    // ---- limits & robustness ----

    #[test]
    fn oversized_extraction_is_capped() {
        // One stored entry larger than a tiny injected byte ceiling → aborted.
        let dest = tempfile::tempdir().unwrap();
        let mut zip = archive(stored_zip("big.bin", &[0u8; 4096]));
        let err = extract_entries_bounded(&mut zip, dest.path(), 1024, 100)
            .expect_err("extraction past the byte cap must abort");
        assert_eq!(err.rule_id, RULE_ARCHIVE_TOO_LARGE);
    }

    #[test]
    fn too_many_entries_is_capped() {
        let dest = tempfile::tempdir().unwrap();
        let mut zip = archive(zip_bytes(&[("a", b"1"), ("b", b"2"), ("c", b"3")]));
        let err = extract_entries_bounded(&mut zip, dest.path(), 1 << 30, 2)
            .expect_err("too many entries must abort");
        assert_eq!(err.rule_id, RULE_ARCHIVE_TOO_LARGE);
    }

    #[test]
    fn extracts_a_zip64_large_file_entry() {
        // large_file(true) forces zip64 headers; a few MB exercises the path.
        let data = vec![0xABu8; 3 * 1024 * 1024];
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().large_file(true);
        writer.start_file("big.bin", options).unwrap();
        writer.write_all(&data).unwrap();
        let bytes = writer.finish().unwrap().into_inner();

        let dest = tempfile::tempdir().unwrap();
        let mut zip = archive(bytes);
        let findings = extract_entries(&mut zip, dest.path()).expect("zip64 entry extracts");
        assert!(findings.is_empty());
        assert_eq!(fs::read(dest.path().join("big.bin")).unwrap(), data);
    }

    /// Extract the hand-rolled fixture `fixtures/<name>` through the real zip path.
    fn extract_fixture(name: &str) -> Workspace {
        let zip = crate::testsupport::build_fixture_zip(name);
        let (ws, findings) = extract_zip(zip.path()).expect("fixture extracts");
        assert!(findings.is_empty(), "{name}: {findings:?}");
        ws
    }

    #[test]
    fn utf16_manifests_are_detected_like_utf8_ones() {
        // FR-ING-03 over real packages whose manifest is UTF-16, in both byte
        // orders: the same format and version as UTF-8, and no finding.
        let cases = [
            (
                "scorm2004/utf16",
                ScormVersion::V2004 {
                    edition: Some("4th Edition".to_string()),
                },
            ),
            ("scorm12/utf16-be", ScormVersion::V12),
            // The declaration is wrong, but the bytes still tell the encoding.
            ("scorm12/encoding-mismatch", ScormVersion::V12),
        ];
        for (name, version) in cases {
            let ws = extract_fixture(name);
            let manifest = fs::read(ws.path().join("imsmanifest.xml")).unwrap();
            assert!(manifest.starts_with(&[0xFF, 0xFE]) || manifest.starts_with(&[0xFE, 0xFF]));
            let (format, findings) = detect_format(ws.path());
            assert_eq!(format, Some(Format::Scorm { version }), "{name}");
            assert!(findings.is_empty(), "{name}: {findings:?}");
        }
    }

    #[test]
    fn undecodable_manifest_is_still_flagged_not_silently_supported() {
        // Bytes that are neither UTF-8 nor UTF-16 → a finding, not a silent
        // "supported SCORM" with zero findings.
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("imsmanifest.xml"),
            b"<manifest>\xFF\xFE</manifest>",
        )
        .unwrap();
        let (format, findings) = detect_format(dir.path());
        assert!(matches!(format, Some(Format::Scorm { .. })));
        let finding = findings
            .iter()
            .find(|f| f.rule_id == RULE_FORMAT_MANIFEST_UNREADABLE)
            .expect("an unreadable manifest must produce a finding");
        assert!(
            finding.message.contains("UTF-8 and UTF-16"),
            "{}",
            finding.message
        );

        // A UTF-16 byte order mark followed by a broken surrogate pair.
        let mut bytes = vec![0xFF, 0xFE];
        for unit in [0x3C, 0xDC00, 0x3E] {
            bytes.extend_from_slice(&u16::to_le_bytes(unit));
        }
        fs::write(dir.path().join("imsmanifest.xml"), &bytes).unwrap();
        let (_, findings) = detect_format(dir.path());
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_FORMAT_MANIFEST_UNREADABLE));
    }

    #[test]
    fn a_manifest_longer_than_the_detection_cap_is_cut_between_characters() {
        // Detection reads the first MAX_MANIFEST_BYTES. A character split by that
        // cap must not make the manifest "unreadable": in UTF-8 ("é" across the
        // cap) and in UTF-16 (a surrogate pair across it).
        let head = "<manifest><metadata><schemaversion>1.2</schemaversion></metadata><!--";
        let dir = tempfile::tempdir().unwrap();

        let mut utf8 = head.as_bytes().to_vec();
        utf8.resize(MAX_MANIFEST_BYTES as usize - 1, b'x');
        utf8.extend_from_slice("é--></manifest>".as_bytes());
        fs::write(dir.path().join("imsmanifest.xml"), &utf8).unwrap();
        let (format, findings) = detect_format(dir.path());
        assert_eq!(
            format,
            Some(Format::Scorm {
                version: ScormVersion::V12
            })
        );
        assert!(findings.is_empty(), "{findings:?}");

        let mut utf16: Vec<u8> = vec![0xFF, 0xFE];
        for unit in head.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        utf16.resize(MAX_MANIFEST_BYTES as usize - 2, 0);
        for pair in utf16[2 + head.len() * 2..].chunks_exact_mut(2) {
            pair.copy_from_slice(&u16::from(b'x').to_le_bytes());
        }
        for unit in "𝄞--></manifest>".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(dir.path().join("imsmanifest.xml"), &utf16).unwrap();
        let (format, findings) = detect_format(dir.path());
        assert_eq!(
            format,
            Some(Format::Scorm {
                version: ScormVersion::V12
            })
        );
        assert!(findings.is_empty(), "{findings:?}");
    }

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

    // NFR-04 perf: ingest + validate of a ~100 MB package must be well under the
    // 5 s reference-hardware budget. #[ignore]d so it stays out of the gating
    // suite (heavy I/O, timing); run via `npm run perf` (release) for the number.
    // The assertion only catches a CATASTROPHIC regression — the real budget is
    // measured on reference hardware, see docs/PERF.md.
    #[test]
    #[ignore = "perf: run via `npm run perf`"]
    fn perf_ingest_100mb() {
        let manifest =
            fs::read(crate::testsupport::fixtures_root().join("scorm12/minimal/imsmanifest.xml"))
                .unwrap();
        // A real 100 MB package is mostly already-compressed media, so model it as a
        // 100 MB asset STORED uncompressed (not deflated) with a non-zero fill — so
        // the .zip is genuinely ~100 MB and extraction does a real 100 MB read+write,
        // not a trivial inflate of zeros written to a sparse file (which would make
        // the number meaningless).
        let big = vec![0xABu8; 100 * 1024 * 1024];
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let zip = {
            let mut w = ZipWriter::new(Cursor::new(Vec::new()));
            w.start_file("imsmanifest.xml", SimpleFileOptions::default())
                .unwrap();
            w.write_all(&manifest).unwrap();
            w.start_file("content/big.bin", stored).unwrap();
            w.write_all(&big).unwrap();
            w.finish().unwrap().into_inner()
        };
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pkg.zip");
        fs::write(&zip_path, &zip).unwrap();

        let t = std::time::Instant::now();
        let (ws, _) = extract_zip(&zip_path).expect("extract 100 MB package");
        let _ = detect_format(ws.path());
        let xml = fs::read_to_string(ws.path().join("imsmanifest.xml")).unwrap();
        let _ = crate::manifest::parse(&xml);
        let elapsed = t.elapsed();

        eprintln!(
            "PERF ingest_100mb {:.3}s (budget 5s)",
            elapsed.as_secs_f64()
        );
        assert!(
            elapsed.as_secs() < 60,
            "catastrophic ingest regression: {elapsed:?}"
        );
    }

    // APP-04: one entry with a pathologically deep name is rejected before it can
    // force tens of thousands of mkdirs from a few bytes (Prime Directive 2).
    #[test]
    fn deeply_nested_entry_name_is_rejected() {
        let name = "a/".repeat(MAX_PATH_SEGMENTS + 10) + "f.txt";
        let dest = tempfile::tempdir().unwrap();
        let mut zip = archive(zip_bytes(&[(name.as_str(), b"x")]));
        let err = extract_entries(&mut zip, dest.path())
            .expect_err("a pathologically deep name is rejected");
        assert_eq!(err.rule_id, RULE_ARCHIVE_TOO_LARGE);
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

    #[test]
    fn a_second_conformica_leaves_the_first_ones_workspace_alone() {
        let base = tempfile::tempdir().unwrap();
        let orphan = base.path().join("pkg-orphan");
        fs::create_dir_all(&orphan).unwrap();

        let first = sweep_unless_in_use(base.path()).unwrap();
        assert!(!orphan.exists(), "the first one sweeps");
        let open = Workspace::create_in(base.path()).unwrap();

        // Two more start while the first is running, and one of them closes.
        let second = sweep_unless_in_use(base.path()).unwrap();
        drop(sweep_unless_in_use(base.path()).unwrap());
        assert!(open.path().is_dir(), "the open package survives");

        // All gone, the first by a crash: the next start sweeps again.
        let left_behind = open.dir.keep();
        drop((first, second));
        // A few tries, because other tests start programs: until one of those has fully
        // started, it holds a copy of every open file, locks included.
        for _ in 0..50 {
            let _next = sweep_unless_in_use(base.path()).unwrap();
            if !left_behind.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("the orphan was never swept");
    }
}
