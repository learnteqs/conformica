//! Conformica backend — thin Tauri shell.
//!
//! Rust owns all canonical session state and conformance verdicts; the webview
//! is a view. Logic lives in the modules below, not in this shell. The shell's
//! only jobs are to stand up the window, bind the embedded loopback server, and
//! expose IPC commands.

pub mod findings;
pub mod ingest;
mod manifest;
mod report;
mod rules;
mod server;
mod session;

#[cfg(test)]
mod testsupport;

use tauri::Manager;

/// State shared with the webview: the ephemeral port the embedded loopback HTTP
/// server is listening on. SCORM (Phase 1) reaches Rust over IPC, not HTTP, so
/// this is exercised lightly until the HTTP-based specs land in Phase 2.
struct ServerState {
    port: u16,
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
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
        .invoke_handler(tauri::generate_handler![server_port, server_health])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
