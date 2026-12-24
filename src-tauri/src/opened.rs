//! A package the system hands to Conformica: "Open With" in a file manager, or a
//! path on the command line (FR-APP-01, FR-ING-01).
//!
//! The path only waits here. The inspector takes it with a command that needs the
//! inspector key like every other (see `inspector`), and loads it the way it loads a
//! dropped file. So the key is claimed first, as always, and nothing is extracted
//! before the window can show it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The event that tells a running inspector to take a new path. It carries no path,
/// because a course page could be listening too.
#[cfg(target_os = "macos")]
pub const OPENED_EVENT: &str = "opened-file";

/// The package waiting to be loaded, if any.
#[derive(Default)]
pub struct OpenedFile(Mutex<Option<String>>);

impl OpenedFile {
    /// From the command-line arguments after the program's own name. Windows and Linux
    /// start the app with the chosen file as its argument.
    pub fn from_args(args: impl IntoIterator<Item = OsString>) -> Self {
        let opened = Self::default();
        let file = args
            .into_iter()
            .find(|arg| !arg.is_empty() && !arg.to_string_lossy().starts_with('-'));
        if let Some(file) = file {
            opened.set(Path::new(&file));
        }
        opened
    }

    /// Hold `path` until the inspector takes it. The path is made absolute, because it
    /// also goes into the recent list. A name that isn't valid Unicode is kept as close
    /// as it can be, so the load fails with a message instead of doing nothing.
    pub fn set(&self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
        *self.0.lock().unwrap() = Some(path.to_string_lossy().into_owned());
    }

    /// Hand the path over, once: a reloaded inspector must not load it again.
    pub fn take(&self) -> Option<String> {
        self.0.lock().unwrap().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(args: &[&str]) -> Option<String> {
        OpenedFile::from_args(args.iter().map(OsString::from)).take()
    }

    #[test]
    fn the_file_argument_waits_and_is_handed_over_once() {
        let file = std::env::temp_dir().join("My Course.zip");
        let file = file.to_str().unwrap();
        let opened = OpenedFile::from_args([OsString::from(file)]);
        assert_eq!(opened.take().as_deref(), Some(file));
        assert_eq!(opened.take(), None);
    }

    #[test]
    fn a_plain_start_and_options_open_nothing() {
        assert_eq!(from(&[]), None);
        assert_eq!(from(&[""]), None);
        assert_eq!(from(&["--some-option"]), None);
        // macOS once passed a process number like this one to every app it started.
        assert_eq!(from(&["-psn_0_12345"]), None);
    }

    #[test]
    fn a_relative_path_becomes_absolute() {
        let expected = std::env::current_dir().unwrap().join("course.zip");
        assert_eq!(from(&["course.zip"]).as_deref(), expected.to_str());
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_unicode_is_still_reported() {
        use std::os::unix::ffi::OsStringExt;
        let opened = OpenedFile::from_args([OsString::from_vec(b"/tmp/caf\xe9.zip".to_vec())]);
        assert_eq!(opened.take().as_deref(), Some("/tmp/caf\u{fffd}.zip"));
    }
}
