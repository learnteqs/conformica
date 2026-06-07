//! Test-only helpers: assemble hand-rolled fixture packages into `.zip` files
//! at test time. Real-world packages are never committed (see
//! `fixtures/README.md`); only the hand-rolled fixtures under `fixtures/` are
//! zipped here. From Sprint 1 this is the test vehicle for ingestion.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

/// Absolute path to the repo's `fixtures/` directory (sibling of `src-tauri`).
pub fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has a parent directory")
        .join("fixtures")
}

/// Zips the hand-rolled fixture directory `fixtures/<name>` into a temporary
/// `.zip`, preserving relative paths in deterministic (sorted) order. The
/// returned temp file is deleted when dropped.
pub fn build_fixture_zip(name: &str) -> NamedTempFile {
    let dir = fixtures_root().join(name);
    assert!(dir.is_dir(), "fixture dir not found: {}", dir.display());

    let file = NamedTempFile::new().expect("create temp zip");
    let mut zip = ZipWriter::new(file.reopen().expect("reopen temp zip"));
    add_dir(&mut zip, &dir, &dir);
    zip.finish().expect("finalize zip");
    file
}

fn add_dir(zip: &mut ZipWriter<fs::File>, base: &Path, dir: &Path) {
    let options = SimpleFileOptions::default();
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read fixture dir")
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    paths.sort();

    for path in paths {
        let rel = path
            .strip_prefix(base)
            .expect("path under base")
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            zip.add_directory(format!("{rel}/"), options)
                .expect("add directory");
            add_dir(zip, base, &path);
        } else {
            zip.start_file(rel, options).expect("start file");
            let bytes = fs::read(&path).expect("read fixture file");
            zip.write_all(&bytes).expect("write fixture bytes");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn builds_a_readable_zip_from_a_fixture_dir() {
        let zip_file = build_fixture_zip("scorm12/minimal");
        let opened = fs::File::open(zip_file.path()).expect("open built zip");
        let mut archive = zip::ZipArchive::new(opened).expect("parse built zip");

        // Both hand-rolled fixture files must round-trip into the zip.
        assert!(
            archive.by_name("index.html").is_ok(),
            "index.html present in zip"
        );
        let mut manifest = archive
            .by_name("imsmanifest.xml")
            .expect("imsmanifest.xml present in zip");
        let mut contents = String::new();
        manifest.read_to_string(&mut contents).unwrap();
        assert!(contents.contains("<manifest"), "entry should be a manifest");
    }
}
