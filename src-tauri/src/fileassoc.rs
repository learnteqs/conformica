//! Optional, user-initiated OS file-association for SCORM `.zip` packages
//! (FR-APP-01). Conformica deliberately does NOT claim the generic `.zip` type at
//! install — the user opts in from the Tools menu, and only then is the
//! association written. Because that registration is a runtime, per-OS side effect
//! (Windows registry / Linux xdg) it can't be exercised in the headless suite; the
//! constructed commands and desktop entry ARE unit-tested here, and the actual
//! registration is verified by the on-device smoke (docs/SMOKE.md).
//!
//! macOS associates document types at the app-bundle level (`Info.plist`
//! `CFBundleDocumentTypes`), declared at build time — there is no honest
//! user-initiated runtime equivalent, so on macOS the action explains that rather
//! than pretending to register.

use std::path::Path;

/// The xdg MIME type for a zip archive — what a SCORM package is on disk.
const ZIP_MIME: &str = "application/zip";

/// Register the running executable as an "Open With" handler for `.zip`, returning
/// a human-readable result for the inspector to show. Side-effecting per-OS.
pub fn register_zip_open_with(exe: &Path) -> Result<String, String> {
    let exe = exe.to_string_lossy().into_owned();
    #[cfg(target_os = "linux")]
    {
        linux_register(&exe)
    }
    #[cfg(target_os = "windows")]
    {
        if has_package_identity() {
            return Err(STORE_NOTE.to_string());
        }
        windows_register(&exe)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = exe;
        Err(MACOS_NOTE.to_string())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = exe;
        Err("file association isn't supported on this platform".to_string())
    }
}

#[cfg(target_os = "macos")]
const MACOS_NOTE: &str =
    "On macOS, file-type handlers are declared in the app bundle, so Conformica \
     can't register .zip at runtime without claiming it for every zip. Use \
     drag-and-drop or Load package... - or, in Finder, a .zip's Get Info > Open with.";

#[cfg(target_os = "windows")]
const STORE_NOTE: &str =
    "The Microsoft Store version can't add itself to the \"Open With\" list, because \
     its entry would stop working at the next update. Use drag-and-drop or Load \
     package... instead.";

// ── Pure constructors (unit-tested on any OS; the side effects below are not) ──
// Used by the linux/windows side effects + the tests; on other targets only the
// tests reference them, so allow dead_code rather than cfg them out of test reach.

/// The freedesktop `.desktop` entry that makes the running binary an `application/zip`
/// handler. The `Exec` program is double-quoted so a binary path with spaces (e.g.
/// an AppImage under `~/My Apps/`) parses correctly; `%f` passes the opened file.
#[allow(dead_code)]
pub(crate) fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Conformica\n\
         Comment=Inspect a SCORM package\n\
         Exec=\"{exe}\" %f\n\
         MimeType={ZIP_MIME};\n\
         Categories=Development;Education;\n\
         Terminal=false\n"
    )
}

/// The `reg.exe` argument vectors that add the running binary to the per-user (HKCU,
/// no admin) "Open With" list for `.zip`. Order matters: define the app command,
/// then offer it for the `.zip` extension.
#[allow(dead_code)]
pub(crate) fn reg_commands(exe: &str) -> Vec<Vec<String>> {
    let s = |v: &str| v.to_string();
    vec![
        // The app's open command — makes it available in "Open With > Choose another app".
        vec![
            s("add"),
            s(r"HKCU\Software\Classes\Applications\conformica.exe\shell\open\command"),
            s("/ve"),
            s("/d"),
            format!("\"{exe}\" \"%1\""),
            s("/f"),
        ],
        // Offer the app for the .zip extension's Open-With list.
        vec![
            s("add"),
            s(r"HKCU\Software\Classes\.zip\OpenWithList\conformica.exe"),
            s("/f"),
        ],
    ]
}

// ── Per-OS side effects (on-device only) ──────────────────────────────────────

/// The desktop entry's id, which is also its file name.
#[cfg(target_os = "linux")]
const DESKTOP_ID: &str = "conformica.desktop";

/// Where the desktop entry goes, and the variables the desktop's tools get on top of
/// the app's own: none in the app, folders of their own in the tests.
#[cfg(target_os = "linux")]
struct Desktop {
    data_home: std::path::PathBuf,
    env: Vec<(&'static str, std::path::PathBuf)>,
}

#[cfg(target_os = "linux")]
fn linux_register(exe: &str) -> Result<String, String> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })
        .ok_or_else(|| "neither XDG_DATA_HOME nor HOME is set".to_string())?;
    let desktop = Desktop {
        data_home,
        env: Vec::new(),
    };
    desktop.register(exe)
}

#[cfg(target_os = "linux")]
impl Desktop {
    /// Add the app to the "Open With" list and leave the default app for zips as it is.
    ///
    /// The desktop entry alone does the first part. It can also make Conformica the
    /// default: where nothing says which app is, the desktop takes the first one that
    /// can open the type, and looks in the user's own folder first. So the default is
    /// read before and after, and put back if it moved.
    ///
    /// Conformica 1.0.0 made itself the default here. If it is, take its entry away to
    /// see which app comes next, and make that one the default again.
    fn register(&self, exe: &str) -> Result<String, String> {
        let apps = self.data_home.join("applications");
        std::fs::create_dir_all(&apps).map_err(|e| format!("could not create {apps:?}: {e}"))?;
        let entry = apps.join(DESKTOP_ID);
        let ours = |defaults: &[Option<String>]| {
            defaults.iter().any(|id| id.as_deref() == Some(DESKTOP_ID))
        };

        let mut defaults = self.zip_defaults()?;
        if ours(&defaults) {
            let _ = std::fs::remove_file(&entry);
            self.refresh(&apps);
            defaults = self.zip_defaults()?;
        }
        let default = defaults
            .into_iter()
            .next()
            .flatten()
            .filter(|id| id != DESKTOP_ID);

        std::fs::write(&entry, desktop_entry(exe))
            .map_err(|e| format!("could not write {entry:?}: {e}"))?;
        self.refresh(&apps);

        let Some(default) = default else {
            return Ok(
                "Added Conformica to the \"Open With\" list for .zip files. No other app for \
                 them was found, so your system may open them with Conformica by default."
                    .to_string(),
            );
        };
        if ours(&self.zip_defaults()?) {
            self.set_zip_default(&default)?;
        }
        Ok(format!(
            "Added Conformica to the \"Open With\" list for .zip files. The default app for \
             them is {}.",
            default.trim_end_matches(".desktop")
        ))
    }

    /// The id of the app that opens zips by default, if any, as each tool that is
    /// installed sees it: GIO, which the GTK file managers use, then `xdg-mime`, which
    /// `xdg-open` uses on other desktops. They can disagree where nothing names a default.
    fn zip_defaults(&self) -> Result<Vec<Option<String>>, String> {
        let questions: [(&str, &[&str]); 2] = [
            ("gio", &["mime", ZIP_MIME]),
            ("xdg-mime", &["query", "default", ZIP_MIME]),
        ];
        let answers: Vec<_> = questions
            .into_iter()
            .filter_map(|(tool, args)| self.run(tool, args).ok())
            .map(|output| {
                // `gio` answers with a sentence that ends in the id, then lists other apps.
                let answer = String::from_utf8_lossy(&output.stdout).into_owned();
                let id = answer.lines().next()?.split(' ').next_back()?;
                id.ends_with(".desktop").then(|| id.to_string())
            })
            .collect();
        if answers.is_empty() {
            return Err(
                "neither gio nor xdg-mime is installed, so Conformica can't tell \
                        which app opens .zip files and left everything as it was"
                    .to_string(),
            );
        }
        Ok(answers)
    }

    fn set_zip_default(&self, id: &str) -> Result<(), String> {
        let done = |output: std::io::Result<std::process::Output>| {
            output.is_ok_and(|output| output.status.success())
        };
        if done(self.run("gio", &["mime", ZIP_MIME, id]))
            || done(self.run("xdg-mime", &["default", id, ZIP_MIME]))
        {
            return Ok(());
        }
        Err(format!(
            "Conformica is in the \"Open With\" list for .zip files, but may now be their \
             default app too: setting it back to {id} failed. You can do that in your file \
             manager."
        ))
    }

    /// Have the desktop notice a changed entry. Not every desktop needs or has the tool.
    fn refresh(&self, apps: &Path) {
        let _ = self.run("update-desktop-database", &[&apps.to_string_lossy()]);
    }

    fn run(&self, tool: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
        std::process::Command::new(tool)
            .args(args)
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .output()
    }
}

/// Whether the app runs from an MSIX package, as the Microsoft Store version does.
/// Its program folder has the version in its name, so a registry entry that points
/// there breaks at the next update, and uninstalling the package may leave it behind.
#[cfg(target_os = "windows")]
fn has_package_identity() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
    }
    const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
    let mut length = 0;
    // SAFETY: a zero length with a null buffer is the documented way to ask only
    // whether there is a package; nothing is written to the buffer.
    let result = unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) };
    result != APPMODEL_ERROR_NO_PACKAGE
}

#[cfg(target_os = "windows")]
fn windows_register(exe: &str) -> Result<String, String> {
    use std::process::Command;
    for args in reg_commands(exe) {
        let status = Command::new("reg")
            .args(&args)
            .status()
            .map_err(|e| format!("reg.exe not available: {e}"))?;
        if !status.success() {
            return Err(format!("reg {args:?} failed"));
        }
    }
    Ok("Added Conformica to the .zip \"Open With\" list (current user).".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn an_ordinary_process_has_no_package_identity() {
        assert!(!has_package_identity());
    }

    #[test]
    fn desktop_entry_declares_the_zip_mime_and_passes_the_file() {
        let d = desktop_entry("/opt/conformica/conformica");
        assert!(d.contains("MimeType=application/zip;"));
        // The Exec program is double-quoted; %f passes the opened file.
        assert!(d.contains("Exec=\"/opt/conformica/conformica\" %f"));
        assert!(d.starts_with("[Desktop Entry]"));
        assert!(d.contains("Type=Application"));
        // A binary path with spaces stays quoted (parses as one argument).
        let spaced = desktop_entry("/home/me/My Apps/conformica");
        assert!(spaced.contains("Exec=\"/home/me/My Apps/conformica\" %f"));
    }

    /// Against the system's real tools, in folders of its own (see `verify.yml` for the
    /// packages they come from).
    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;
        use std::path::PathBuf;

        const ARCHIVER: &str = "archiver.desktop";

        /// A user's and a system's folders; the system has an archiver if asked for.
        fn desktop(root: &Path, with_archiver: bool) -> Desktop {
            let dir = |name: &str| -> PathBuf {
                let dir = root.join(name);
                std::fs::create_dir_all(dir.join("applications")).unwrap();
                dir
            };
            let system = dir("system");
            if with_archiver {
                let entry = "[Desktop Entry]\nType=Application\nName=Archiver\n\
                             Exec=/bin/true %f\nMimeType=application/zip;\n";
                std::fs::write(system.join("applications").join(ARCHIVER), entry).unwrap();
            }
            let desktop = Desktop {
                data_home: dir("data"),
                env: vec![
                    ("HOME", root.to_path_buf()),
                    ("XDG_DATA_HOME", dir("data")),
                    ("XDG_DATA_DIRS", system.clone()),
                    ("XDG_CONFIG_HOME", dir("config")),
                    ("XDG_CONFIG_DIRS", dir("system-config")),
                    ("XDG_CURRENT_DESKTOP", PathBuf::new()),
                ],
            };
            desktop.refresh(&system.join("applications"));
            desktop
        }

        /// Both tools name this app as the default.
        fn default_is(desktop: &Desktop, id: Option<&str>) -> bool {
            let id = id.map(str::to_string);
            desktop.zip_defaults().unwrap() == [id.clone(), id]
        }

        fn offered(desktop: &Desktop) -> bool {
            let listed = desktop.run("gio", &["mime", ZIP_MIME]).unwrap().stdout;
            let listed = String::from_utf8(listed).unwrap();
            listed.lines().any(|line| line.trim() == DESKTOP_ID)
        }

        #[test]
        fn registering_offers_conformica_and_keeps_the_default_app() {
            let root = tempfile::tempdir().unwrap();
            let desktop = desktop(root.path(), true);
            assert!(default_is(&desktop, Some(ARCHIVER)));

            // Twice: registering again, after moving the app for example, changes nothing.
            for _ in 0..2 {
                let message = desktop.register("/bin/true").unwrap();
                assert!(message.ends_with("is archiver."), "{message}");
                assert!(offered(&desktop));
                assert!(default_is(&desktop, Some(ARCHIVER)));
            }
        }

        #[test]
        fn registering_undoes_the_default_that_1_0_0_set() {
            let root = tempfile::tempdir().unwrap();
            let desktop = desktop(root.path(), true);
            // What 1.0.0 did.
            let apps = desktop.data_home.join("applications");
            std::fs::write(apps.join(DESKTOP_ID), desktop_entry("/bin/true")).unwrap();
            desktop
                .run("xdg-mime", &["default", DESKTOP_ID, ZIP_MIME])
                .unwrap();
            desktop.refresh(&apps);
            assert!(default_is(&desktop, Some(DESKTOP_ID)));

            desktop.register("/bin/true").unwrap();
            assert!(offered(&desktop));
            assert!(default_is(&desktop, Some(ARCHIVER)));
        }

        #[test]
        fn registering_says_so_when_no_other_app_opens_zips() {
            let root = tempfile::tempdir().unwrap();
            let desktop = desktop(root.path(), false);
            assert!(default_is(&desktop, None));
            for _ in 0..2 {
                let message = desktop.register("/bin/true").unwrap();
                assert!(message.contains("No other app"), "{message}");
                assert!(offered(&desktop));
            }
        }
    }

    #[test]
    fn reg_commands_target_hkcu_and_quote_the_exe() {
        let cmds = reg_commands(r"C:\Program Files\Conformica\conformica.exe");
        // Per-user only — never HKLM (which would need admin).
        assert!(cmds.iter().flatten().all(|a| !a.contains("HKLM")));
        assert!(cmds.iter().any(|c| c
            .iter()
            .any(|a| a.contains(r"Applications\conformica.exe\shell\open\command"))));
        assert!(cmds
            .iter()
            .any(|c| c.iter().any(|a| a.contains(r".zip\OpenWithList"))));
        // The open command quotes the exe and forwards the file as %1.
        assert!(cmds[0]
            .iter()
            .any(|a| a == r#""C:\Program Files\Conformica\conformica.exe" "%1""#));
    }
}
