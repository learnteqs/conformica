//! Conformica backend — thin Tauri shell.
//!
//! Rust owns all canonical session state and conformance verdicts; the webview
//! is a view. Logic lives in the modules below, not in this shell. The shell's
//! only jobs are to stand up the window, bind the embedded loopback server, and
//! expose IPC commands.

pub mod findings;
pub mod ingest;
pub mod manifest;
mod report;
mod rules;
mod server;
mod session;

#[cfg(test)]
mod testsupport;

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::Manager;

use findings::{Finding, Location, Severity};
use ingest::Format;

/// State shared with the webview: the ephemeral port the embedded loopback HTTP
/// server is listening on. SCORM (Phase 1) reaches Rust over IPC, not HTTP, so
/// this is exercised lightly until the HTTP-based specs land in Phase 2.
struct ServerState {
    port: u16,
}

/// The currently-open package's extracted workspace, if any. Replacing it drops
/// the previous workspace, which removes its temp files (FR-ING-02). The
/// content-serving layer reads it from Sprint 3.
#[derive(Default)]
struct AppState {
    current: Mutex<Option<ingest::Workspace>>,
}

/// Returns the ephemeral port of the embedded loopback server.
#[tauri::command]
fn server_port(state: tauri::State<'_, ServerState>) -> u16 {
    state.port
}

/// Performs a loopback health check against the embedded server and reports
/// whether `/health` answered `200`. Done in Rust (not a cross-origin browser
/// fetch) so it works in Phase 1, before the webview-origin CORS layer lands
/// (FR-APP-02, Phase 2).
#[tauri::command]
async fn server_health(port: u16) -> bool {
    server::check_health(port).await
}

/// What `load_package` returns to the inspector: package identity plus the
/// ingestion findings.
#[derive(Serialize)]
struct LoadResult {
    name: String,
    sha256: String,
    format: Option<Format>,
    label: Option<String>,
    findings: Vec<Finding>,
}

struct IngestOutcome {
    workspace: Option<ingest::Workspace>,
    result: LoadResult,
}

/// Ingest a package file: hash it, extract it safely, detect its format, and
/// collect findings. Blocking — the command below runs it off the UI thread.
fn ingest_package(path: PathBuf) -> IngestOutcome {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    // Hash for package identity (FR-SES-03). A failure becomes a finding rather
    // than a silent empty hash masquerading as a valid identity.
    let (sha256, hash_finding) = match ingest::file_sha256(&path) {
        Ok(hash) => (hash, None),
        Err(err) => (
            String::new(),
            Some(
                Finding::new(
                    ingest::RULE_HASH_UNREADABLE,
                    Severity::Warning,
                    format!("could not hash the package for its identity: {err}"),
                )
                .with_location(Location::file(name.clone())),
            ),
        ),
    };

    match ingest::extract_zip(&path) {
        Ok((workspace, mut findings)) => {
            let (format, mut detect_findings) = ingest::detect_format(workspace.path());
            findings.append(&mut detect_findings);
            findings.extend(hash_finding);
            let label = format.as_ref().map(Format::label);
            IngestOutcome {
                workspace: Some(workspace),
                result: LoadResult {
                    name,
                    sha256,
                    format,
                    label,
                    findings,
                },
            }
        }
        Err(finding) => {
            let mut findings = vec![finding];
            findings.extend(hash_finding);
            IngestOutcome {
                workspace: None,
                result: LoadResult {
                    name,
                    sha256,
                    format: None,
                    label: None,
                    findings,
                },
            }
        }
    }
}

/// Load a package from a filesystem path: extract, detect, hash, and return the
/// findings. Replaces any currently-open package (FR-ING-01). The heavy work
/// runs off the UI thread so the inspector stays responsive.
#[tauri::command]
async fn load_package(
    path: String,
    state: tauri::State<'_, AppState>,
) -> Result<LoadResult, String> {
    let outcome = tauri::async_runtime::spawn_blocking(move || ingest_package(PathBuf::from(path)))
        .await
        .map_err(|err| format!("ingestion task failed: {err}"))?;
    // Replace the open package only on a successful extraction — a failed load
    // must not evict the previously-good package's workspace (FR-ING-02).
    if outcome.workspace.is_some() {
        *state.current.lock().unwrap() = outcome.workspace;
    }
    Ok(outcome.result)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Clear any temp workspaces left by a crashed run (FR-ING-02).
            let _ = ingest::sweep_orphan_workspaces();
            app.manage(AppState::default());

            // Bind the loopback server up front so its port is known before the
            // webview loads, then serve it on Tauri's async runtime. It never
            // binds a non-loopback interface (FR-APP-02).
            let listener = server::bind_loopback()?;
            let port = listener.local_addr()?.port();
            app.manage(ServerState { port });
            tauri::async_runtime::spawn(async move {
                if let Err(err) = server::serve(listener).await {
                    eprintln!("conformica: embedded server stopped: {err}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            server_port,
            server_health,
            load_package
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|handle, event| {
        // Tauri exits via process::exit, which skips destructors — drop the live
        // workspace on exit so its extracted files are removed (FR-ING-02, NFR-01).
        if let tauri::RunEvent::ExitRequested { .. } = event {
            if let Some(state) = handle.try_state::<AppState>() {
                let _ = state.current.lock().unwrap().take();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ingest_package_loads_a_clean_scorm_fixture() {
        let zip = crate::testsupport::build_fixture_zip("scorm12/minimal");
        let outcome = ingest_package(zip.path().to_path_buf());

        assert!(
            outcome.workspace.is_some(),
            "workspace kept for the session"
        );
        assert_eq!(outcome.result.label.as_deref(), Some("SCORM 1.2"));
        assert!(!outcome.result.sha256.is_empty());
        assert!(
            !outcome
                .result
                .findings
                .iter()
                .any(|f| matches!(f.severity, findings::Severity::Error)),
            "a clean minimal package has no error findings"
        );
    }

    #[test]
    fn ingestion_is_deterministic() {
        let zip = crate::testsupport::build_fixture_zip("scorm12/minimal");
        let path = zip.path().to_path_buf();
        let first = ingest_package(path.clone());
        let second = ingest_package(path);
        assert_eq!(first.result.findings, second.result.findings);
        assert_eq!(first.result.sha256, second.result.sha256);
        assert_eq!(first.result.label, second.result.label);
    }
}
