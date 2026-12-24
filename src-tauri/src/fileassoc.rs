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

#[cfg(target_os = "linux")]
fn linux_register(exe: &str) -> Result<String, String> {
    use std::process::Command;
    let apps = dirs_applications()?;
    std::fs::create_dir_all(&apps).map_err(|e| format!("could not create {apps:?}: {e}"))?;
    let desktop = apps.join("conformica.desktop");
    std::fs::write(&desktop, desktop_entry(exe))
        .map_err(|e| format!("could not write {desktop:?}: {e}"))?;
    let status = Command::new("xdg-mime")
        .args(["default", "conformica.desktop", ZIP_MIME])
        .status()
        .map_err(|e| format!("xdg-mime not available: {e}"))?;
    if !status.success() {
        return Err("xdg-mime exited with an error".to_string());
    }
    let _ = Command::new("update-desktop-database").arg(&apps).status();
    Ok(format!("Registered as a .zip handler ({desktop:?})."))
}

#[cfg(target_os = "linux")]
fn dirs_applications() -> Result<std::path::PathBuf, String> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })
        .ok_or_else(|| "neither XDG_DATA_HOME nor HOME is set".to_string())?;
    Ok(base.join("applications"))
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
