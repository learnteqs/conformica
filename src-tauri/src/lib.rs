//! Conformica backend — thin Tauri shell.
//!
//! Rust owns all canonical session state and conformance verdicts; the webview
//! is a view. Logic lives in the modules below, not in this shell. The shell's
//! only jobs are to stand up the window, bind the embedded loopback server, and
//! expose IPC commands.

mod cmi;
mod content;
mod coverage;
mod fileassoc;
pub mod findings;
mod flow;
pub mod ingest;
mod inspector;
#[cfg(target_os = "macos")]
mod mac;
pub mod manifest;
mod nav;
mod opened;
mod recent;
mod report;
mod rules;
mod runtime;
mod server;
mod session;
#[cfg(target_os = "macos")]
mod webrtc;
mod xmltext;

#[cfg(test)]
mod replay;
#[cfg(test)]
mod testsupport;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

use findings::{Finding, Location, Severity};
use ingest::Format;
use inspector::InspectorKey;
use opened::OpenedFile;

/// State shared with the webview: the ephemeral port the embedded loopback HTTP
/// server is listening on. SCORM (Phase 1) reaches Rust over IPC, not HTTP, so
/// this is exercised lightly until the HTTP-based specs land in Phase 2. `None` in the
/// Mac App Store version, which doesn't start it until then (see `setup`).
struct ServerState {
    port: Option<u16>,
}

/// The currently-open package's extracted workspace, if any. Replacing it drops
/// the previous workspace, which removes its temp files (FR-ING-02). The
/// content-serving layer reads it.
#[derive(Default)]
struct AppState {
    current: Mutex<Option<ingest::Workspace>>,
    /// The open package's identity + ingestion findings, cached so the inspector
    /// can restore the Package view after a webview reload — the extracted
    /// workspace alone can't recover the original file name or hash. Mirrors
    /// `current`: set together on a successful load.
    current_package: Mutex<Option<LoadResult>>,
    /// The canonical session-event store — the spine every transport feeds and
    /// every view reads (FR-SES-01). Survives a webview reload.
    session: Mutex<session::SessionStore>,
    /// The open package's `<adlcp:masteryscore>` (SCORM 1.2), parsed to a number,
    /// cached when the manifest is parsed so the per-session runtime check can run
    /// the informational mastery-score analysis (S12-04) without re-reading the
    /// manifest. `None` until the manifest is parsed, or if absent/unparseable.
    launch_mastery_score: Mutex<Option<f64>>,
    /// The open package's static (manifest validation) findings, cached when the
    /// manifest is parsed so the headline verdict (`get_verdict`) folds them in
    /// without re-parsing — otherwise a clean runtime session would headline
    /// "conformant" while a package error sat unmentioned (Prime Directive 1).
    /// Empty until the manifest is parsed; the ingest findings live in
    /// `load_findings`.
    manifest_findings: Mutex<Vec<Finding>>,
    /// The most recent load's ingestion findings — set on *every* load, success or
    /// failure. The verdict folds these in so a failed extraction (which does not
    /// update `current_package`) still drives the headline: otherwise a corrupt zip
    /// would list its `ING-*` error in the panel while the header read "conformant"
    /// (Prime Directive 1). On success these equal `current_package`'s findings.
    load_findings: Mutex<Vec<Finding>>,
    /// Whether the open package declares IMS Simple Sequencing (FR-S20-08), cached
    /// when the manifest is parsed so the coverage statement can carry the honest
    /// "not exercised" notice. Phase 1 never executes sequencing.
    declares_sequencing: Mutex<bool>,
    /// The parsed manifest, cached when `get_manifest` runs so the flow-navigation
    /// commands (`resolve_nav`/`nav_validity`, FR-S20-06/07) can answer without
    /// re-reading and re-parsing the manifest on every nav. `None` until the
    /// manifest is parsed, or if it failed to parse.
    parsed_manifest: Mutex<Option<manifest::Manifest>>,
}

/// Hand the inspector the key that every other command requires (FR-LCH-02a; see
/// `inspector`). Answers only until the first package load begins.
#[tauri::command]
fn claim_inspector_key(key: tauri::State<'_, Arc<InspectorKey>>) -> Result<String, String> {
    key.claim()
        .ok_or_else(|| "the inspector key is no longer handed out".to_string())
}

/// Returns the ephemeral port of the embedded loopback server, if it runs.
#[tauri::command]
fn server_port(state: tauri::State<'_, ServerState>) -> Option<u16> {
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

/// The package the system opened Conformica with, if one is waiting (FR-APP-01; see
/// `opened`). The inspector loads it through `load_package`, like any other.
#[tauri::command]
fn take_opened_file(opened: tauri::State<'_, OpenedFile>) -> Option<String> {
    opened.take()
}

/// What `load_package` returns to the inspector: package identity plus the
/// ingestion findings. Cloned into `AppState::current_package` so a reload can
/// restore the Package view.
#[derive(Serialize, Clone)]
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
    key: tauri::State<'_, Arc<InspectorKey>>,
) -> Result<LoadResult, String> {
    // From here on a course page may run, so the inspector key is no longer handed out.
    key.seal();
    let mut outcome =
        tauri::async_runtime::spawn_blocking(move || ingest_package(PathBuf::from(path)))
            .await
            .map_err(|err| format!("ingestion task failed: {err}"))?;
    // Attribute findings from the rule registry (FR-CNF-04) before caching/return,
    // so the Package view and a reload-restore see consistent attribution.
    outcome.result.findings = rules::attributed(outcome.result.findings);
    // Record this load's findings for the verdict on EVERY load — including a
    // failed extraction, which doesn't update `current_package` but whose ING-*
    // error the panel still shows. Without this the header could read "conformant"
    // over a corrupt package (Prime Directive 1).
    *state.load_findings.lock().unwrap() = outcome.result.findings.clone();
    // Replace the open package only on a successful extraction — a failed load
    // must not evict the previously-good package's workspace (FR-ING-02).
    if outcome.workspace.is_some() {
        *state.current.lock().unwrap() = outcome.workspace;
        // Cache the identity/findings alongside the workspace so a webview reload
        // can restore the Package view (see `current_package`).
        *state.current_package.lock().unwrap() = Some(outcome.result.clone());
        // A newly loaded package is a fresh conformance session: drop the prior
        // package's captured calls (and the findings / CMI model derived from
        // them) so they cannot bleed into the new package's verdict or panes
        // (Prime Directive 1). Only on success, for the same reason as above.
        state.session.lock().unwrap().reset();
        // Drop the prior package's masteryscore; the new one's is set when its
        // manifest is parsed (below), so a stale value can't reach the analysis.
        *state.launch_mastery_score.lock().unwrap() = None;
        // Likewise drop the prior package's static findings; the new one's are
        // cached when its manifest is parsed (Prime Directive 1: no cross-package
        // bleed into the verdict).
        state.manifest_findings.lock().unwrap().clear();
        *state.declares_sequencing.lock().unwrap() = false;
        // Drop the prior package's parsed manifest so a non-SCORM load (which never
        // calls get_manifest) can't leave the old nav model answering nav commands.
        *state.parsed_manifest.lock().unwrap() = None;
    }
    Ok(outcome.result)
}

/// The currently-open package's identity + ingestion findings, if any. Lets the
/// inspector restore the Package view after a webview reload: Rust owns the
/// canonical state and keeps the workspace open across a reload, so the UI just
/// re-fetches (the session log restores separately via `get_session_events`).
///
/// NOTE — deliberate side effect: this realigns `load_findings` to the restored
/// package. It is the *only* signal that distinguishes "a reload is now showing
/// `current_package`" from "a failed load is showing its error while
/// `current_package` still holds the prior good package" — the backend state is
/// identical in both, so the verdict can't tell them apart without it. Callers
/// should treat this as the reload-restore entry point, not a pure getter. A
/// verdict fetched concurrently may briefly reflect the pre-realign findings; that
/// only ever *over*-reports (the safe direction) and self-corrects on the next
/// refresh.
#[tauri::command]
fn current_package(state: tauri::State<'_, AppState>) -> Option<LoadResult> {
    let pkg = state.current_package.lock().unwrap().clone();
    if let Some(p) = &pkg {
        *state.load_findings.lock().unwrap() = p.findings.clone();
    }
    pkg
}

/// The parsed manifest tree plus its validation findings (FR-VAL-*).
#[derive(Serialize)]
struct ManifestResult {
    manifest: Option<manifest::Manifest>,
    findings: Vec<Finding>,
    /// The default launchable unit + its CMI-init values (FR-LCH-03/S12-05), if any.
    default_launch: Option<manifest::LaunchTarget>,
}

/// Parse and validate the currently-open package's `imsmanifest.xml`. Runs off
/// the UI thread; errors only if no package is open.
#[tauri::command]
async fn get_manifest(state: tauri::State<'_, AppState>) -> Result<ManifestResult, String> {
    let root = {
        let current = state.current.lock().unwrap();
        current.as_ref().map(|ws| ws.path().to_path_buf())
    };
    let Some(root) = root else {
        return Err("no package is loaded".to_string());
    };
    let result = tauri::async_runtime::spawn_blocking(move || parse_manifest_at(&root))
        .await
        .map_err(|err| format!("manifest task failed: {err}"))?;
    // Cache the default unit's masteryscore (SCORM 1.2) for the per-session
    // mastery-score analysis (S12-04). Parsed leniently — an absent or
    // non-numeric value simply disables the informational check.
    *state.launch_mastery_score.lock().unwrap() = result
        .default_launch
        .as_ref()
        .and_then(|t| t.mastery_score.as_deref())
        .and_then(|s| s.trim().parse::<f64>().ok());
    // Cache the static findings so the headline verdict folds them in (see
    // `manifest_findings`).
    *state.manifest_findings.lock().unwrap() = result.findings.clone();
    // Cache whether the package declares sequencing, for the FR-S20-08 notice.
    *state.declares_sequencing.lock().unwrap() = result
        .manifest
        .as_ref()
        .map(manifest::declares_sequencing)
        .unwrap_or(false);
    // Cache the parsed manifest so the flow-navigation commands answer without
    // re-parsing (None if the parse failed — they then have no nav model).
    *state.parsed_manifest.lock().unwrap() = result.manifest.clone();
    Ok(result)
}

fn parse_manifest_at(root: &Path) -> ManifestResult {
    let decoded = match read_manifest_capped(&root.join("imsmanifest.xml")) {
        Ok(decoded) => decoded,
        Err(finding) => {
            return ManifestResult {
                manifest: None,
                findings: rules::attributed(vec![finding]),
                default_launch: None,
            };
        }
    };
    let (parsed, mut findings) = manifest::parse(&decoded.text);
    findings.extend(manifest::check_encoding(&decoded));
    let default_launch = parsed.as_ref().and_then(manifest::default_launch);
    if let Some(parsed_manifest) = &parsed {
        findings.extend(manifest::check_file_inventory(parsed_manifest, root));
    }
    ManifestResult {
        manifest: parsed,
        findings: rules::attributed(findings),
        default_launch,
    }
}

/// Resolve a content navigation request to the unit to launch next (FR-S20-07): the
/// inspector calls this when a SCO terminates with a pending `adl.nav.request`, then
/// launches the returned unit (auto-advance). `None` when there is no parsed
/// manifest, the request is out of range, or it names no launchable target.
/// Flow-only — see `flow` and the FR-S20-08 sequencing boundary.
#[tauri::command]
fn resolve_nav(
    state: tauri::State<'_, AppState>,
    current_id: String,
    request: String,
) -> Option<flow::FlowItem> {
    state
        .parsed_manifest
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| flow::resolve_nav(m, &current_id, &request))
}

/// Truthful `adl.nav.request_valid.*` for the currently-launched item (FR-S20-06),
/// in the flow-only model: the inspector hands these to the content wrapper so
/// scorm-again answers the content's `request_valid` reads honestly rather than its
/// permissive default. With no parsed manifest, nothing is navigable.
#[tauri::command]
fn nav_validity(state: tauri::State<'_, AppState>, current_id: String) -> flow::NavValidity {
    match state.parsed_manifest.lock().unwrap().as_ref() {
        Some(m) => flow::nav_validity(m, &current_id),
        None => flow::NavValidity {
            continue_: false,
            previous: false,
            choice: Vec::new(),
        },
    }
}

/// The origin the `content` scheme resolves to in this platform's webview, so the
/// inspector can build content-iframe URLs (FR-LCH-01/-02).
#[tauri::command]
fn content_origin() -> String {
    content::ORIGIN.to_string()
}

/// The simulated-learner identity a launch runs under (FR-LCH-05). Frozen at launch
/// and recorded in the session-start marker for audit (FR-UI-06).
#[derive(serde::Deserialize)]
struct Learner {
    id: String,
    name: String,
}

/// Begin a new SCORM session (the inspector calls this when a SCO launches) under
/// the chosen learner identity. `item` is the launched manifest item. Records a session-start marker (FR-UI-06 audit) and
/// streams it live so the launch — like reset and force-kill — is an explicit event
/// in the log; returns the new session id.
#[tauri::command]
fn start_scorm_session(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    learner: Learner,
    item: String,
) -> Result<u64, String> {
    let asset = state
        .parsed_manifest
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| manifest::is_asset(m, &item));
    let marker = {
        let mut store = state.session.lock().unwrap();
        store.start_session();
        store.record_session_start(learner.id, learner.name, Some((item, asset)))
    };
    let id = marker.session_id;
    app.emit("session:events", [marker])
        .map_err(|err| err.to_string())?;
    Ok(id)
}

/// Record a batch of captured SCORM API calls and stream the stored events to
/// the UI (FR-SES-01/02). The inspector relays these from the content frame's
/// `postMessage` bridge; ordering is preserved by the store's monotonic seq.
#[tauri::command]
fn record_scorm_events(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    calls: Vec<session::ScormCall>,
) -> Result<(), String> {
    let stored = state.session.lock().unwrap().record_scorm(calls);
    app.emit("session:events", &stored)
        .map_err(|err| err.to_string())
}

/// Reset to a fresh attempt (SES-05): record a reset marker so the data-model,
/// resume, and conformance projections scope to the new attempt (empty data
/// model, `entry="ab-initio"`) while the full log is preserved for audit. The
/// marker streams to the UI; the inspector then relaunches the unit ab-initio.
#[tauri::command]
fn reset_session(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let marker = state.session.lock().unwrap().record_reset();
    app.emit("session:events", [marker])
        .map_err(|err| err.to_string())
}

/// The inspector closed the current session's lesson and recorded its last calls
/// (LCH-04): a session that never terminated is flagged now, not only once another
/// lesson starts.
#[tauri::command]
fn session_closed(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    timed_out: bool,
) -> Result<(), String> {
    let marker = state.session.lock().unwrap().record_closed(timed_out);
    app.emit("session:events", [marker])
        .map_err(|err| err.to_string())
}

/// Force-kill the current session (LCH-04): record an abnormal-termination marker
/// so a session that never called `Terminate`/`LMSFinish` is flagged immediately
/// (never a synthetic `Terminate`, which would read as a clean close). The
/// inspector tears down the stage; the kill streams to the UI.
#[tauri::command]
fn force_kill(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let marker = state.session.lock().unwrap().record_force_kill();
    app.emit("session:events", [marker])
        .map_err(|err| err.to_string())
}

/// The full ordered event log — fetched on first load and after a webview reload.
#[tauri::command]
fn get_session_events(state: tauri::State<'_, AppState>) -> Vec<session::SessionEvent> {
    state.session.lock().unwrap().events().to_vec()
}

/// Events at or after `since` (a seq) — an incremental catch-up after a missed
/// stream update, cheaper than re-fetching the whole log.
#[tauri::command]
fn get_session_events_since(
    state: tauri::State<'_, AppState>,
    since: u64,
) -> Vec<session::SessionEvent> {
    state.session.lock().unwrap().events_since(since).to_vec()
}

/// SCORM runtime conformance findings over the captured session stream
/// (FR-S12-02/S20-02): invalid-state calls flagged from the call sequence.
#[tauri::command]
fn get_session_findings(state: tauri::State<'_, AppState>) -> Vec<Finding> {
    let version = scorm_version(&state);
    let mastery = *state.launch_mastery_score.lock().unwrap();
    let store = state.session.lock().unwrap();
    let events = store.events();
    // The live verdict is over the current attempt; capture truncation is a
    // package-wide failure read from the FULL log (the engine no longer re-scopes).
    let truncated = events
        .iter()
        .any(|e| e.kind == session::EventKind::CaptureTruncated);
    rules::attributed(runtime::check(
        session::current_attempt(events),
        version,
        mastery,
        truncated,
    ))
}

/// One session in the SES-04 history surface: its summary, the coverage-qualified
/// verdict tier it would headline (package-static findings ∪ this session's runtime
/// ∪ any package-wide capture truncation), and this run's own runtime finding counts.
#[derive(Serialize)]
struct SessionHistoryEntry {
    session_id: u64,
    /// The live (most recent) session — the only one that may still be running.
    is_current: bool,
    /// The lesson was closed (Terminate, Reset), so even the live session isn't running.
    closed: bool,
    tier: rules::VerdictTier,
    summary: report::SessionSummary,
    /// Counts over THIS session's runtime findings (so the user sees per-run issues,
    /// separate from the package-wide static findings the tier also folds in).
    errors: usize,
    warnings: usize,
    infos: usize,
}

/// The per-session history (FR-SES-04): every session in the open package's log,
/// each with its verdict and summary, ordered oldest→newest. Read-only — the
/// canonical store is untouched; this just projects per-session verdicts the UI
/// switcher browses. Each session's tier is computed by the SAME engine the live
/// verdict uses (no re-derivation), evaluated per attempt so past sessions are
/// judged honestly (SES-04).
#[tauri::command]
fn get_session_history(state: tauri::State<'_, AppState>) -> Vec<SessionHistoryEntry> {
    let version = scorm_version(&state);
    let mastery = *state.launch_mastery_score.lock().unwrap();
    let load = state.load_findings.lock().unwrap().clone();
    let manifest = state.manifest_findings.lock().unwrap().clone();
    let store = state.session.lock().unwrap();
    let events = store.events();
    let truncated = events
        .iter()
        .any(|e| e.kind == session::EventKind::CaptureTruncated);
    let live = events.iter().map(|e| e.session_id).max();
    // A session of an asset, or only a reset marker, tested nothing.
    let launched: std::collections::BTreeSet<u64> = events
        .iter()
        .filter(|e| session::launched(std::slice::from_ref(e)))
        .map(|e| e.session_id)
        .collect();
    runtime::per_session(events, version, mastery)
        .into_iter()
        .map(|(session_id, runtime_findings)| {
            let runtime_findings = rules::attributed(runtime_findings);
            let (mut errors, mut warnings, mut infos) = (0usize, 0usize, 0usize);
            for f in &runtime_findings {
                match f.severity {
                    Severity::Error => errors += 1,
                    Severity::Warning => warnings += 1,
                    Severity::Info => infos += 1,
                }
            }
            // The tier this session would headline: package-static ∪ this session's
            // runtime ∪ the package-wide truncation finding if capture was truncated
            // (so a truncated package's sessions read Indeterminate, never falsely
            // clean — Prime Directive 1).
            let mut all = load.clone();
            all.extend(manifest.iter().cloned());
            all.extend(runtime_findings.iter().cloned());
            if truncated {
                all.push(runtime::capture_truncated_finding());
            }
            SessionHistoryEntry {
                session_id,
                is_current: Some(session_id) == live,
                closed: events
                    .iter()
                    .any(|e| e.session_id == session_id && e.kind == session::EventKind::Closed),
                tier: rules::verdict_tier(&all, launched.contains(&session_id)),
                summary: report::summarize_session(events, session_id),
                errors,
                warnings,
                infos,
            }
        })
        .collect()
}

/// The open package's SCORM version ("12"/"2004") from its detected label, for
/// version-specific rules (e.g. the suspend_data SPM). Defaults to "12".
fn scorm_version(state: &tauri::State<'_, AppState>) -> &'static str {
    match state
        .current_package
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|p| p.label.as_deref())
    {
        Some(label) if label.starts_with("SCORM 2004") => "2004",
        _ => "12",
    }
}

/// The declared rule set (FR-CNF-01): every rule's id, title, severity, citation,
/// area, and attribution. Backs an enumerable `--list-rules`-style surface.
#[tauri::command]
fn get_rules() -> &'static [rules::RuleMeta] {
    rules::rules()
}

/// Tool identity + the license inventory for the About dialog (NFR-08). All runtime
/// dependencies are MIT / Apache-2.0 / BSD-compatible; the notable ones are listed.
#[derive(Serialize)]
struct AboutInfo {
    name: &'static str,
    version: &'static str,
    ruleset_version: &'static str,
    description: &'static str,
    license: &'static str,
    repository: &'static str,
    components: &'static [Component],
}

#[derive(Serialize)]
struct Component {
    name: &'static str,
    license: &'static str,
    role: &'static str,
}

/// Register Conformica as a `.zip` "Open With" handler (FR-APP-01) — user-initiated
/// from the Tools menu, never at install. Per-OS side effect; returns a message to
/// show (success, or on macOS an explanation). See `fileassoc`.
#[tauri::command]
fn register_open_with(app: tauri::AppHandle) -> Result<String, String> {
    // An AppImage runs from a mount that is gone once it closes, so register the
    // AppImage file itself.
    #[cfg(target_os = "linux")]
    if let Some(appimage) = app.env().appimage {
        return fileassoc::register_zip_open_with(Path::new(&appimage));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    let exe =
        std::env::current_exe().map_err(|e| format!("cannot find the running executable: {e}"))?;
    fileassoc::register_zip_open_with(&exe)
}

#[tauri::command]
fn about_info() -> AboutInfo {
    AboutInfo {
        name: "Conformica",
        version: env!("CARGO_PKG_VERSION"),
        ruleset_version: rules::RULESET_VERSION,
        description: "A local-first conformance lab for e-learning content.",
        license: "MIT",
        repository: "https://github.com/learnteqs/conformica",
        components: &[
            Component {
                name: "scorm-again",
                license: "MIT",
                role: "embedded SCORM runtime (LMS)",
            },
            Component {
                name: "Tauri",
                license: "MIT / Apache-2.0",
                role: "desktop shell",
            },
            Component {
                name: "React",
                license: "MIT",
                role: "inspector UI",
            },
            Component {
                name: "axum / tokio",
                license: "MIT",
                role: "embedded loopback server + async runtime",
            },
            Component {
                name: "serde / serde_json",
                license: "MIT / Apache-2.0",
                role: "serialization",
            },
            Component {
                name: "roxmltree",
                license: "MIT / Apache-2.0",
                role: "manifest XML parsing",
            },
            Component {
                name: "zip / sha2 / time",
                license: "MIT / Apache-2.0",
                role: "package extraction, hashing, timestamps",
            },
        ],
    }
}

/// The coverage-qualified conformance verdict over the current session's runtime
/// findings (FR-CNF-02 per-session scope + CNF-03 coverage). The package-static
/// scope folds in with the conformance panel (UI-04).
#[tauri::command]
fn get_verdict(state: tauri::State<'_, AppState>) -> rules::Verdict {
    let version = scorm_version(&state);
    let mastery = *state.launch_mastery_score.lock().unwrap();
    let load = state.load_findings.lock().unwrap().clone();
    let manifest = state.manifest_findings.lock().unwrap().clone();
    // A package that is NOT a supported SCORM package (a recognized-but-unsupported
    // format like cmi5/xAPI/AICC, an unrecognized one, or a load that failed before a
    // format was even detected) was never evaluated — give it honest "not evaluated"
    // coverage, not SCORM-framed coverage that didn't run. The verdict tier is driven
    // by the findings (the format finding → Indeterminate; see rules::verdict_tier),
    // and there is no runtime session for such a package (Prime Directive 1).
    let (supported, label) = match state.current_package.lock().unwrap().as_ref() {
        Some(p) => (
            p.format.as_ref().is_some_and(Format::supported),
            p.label.clone(),
        ),
        None => (false, None),
    };
    if !supported {
        return verdict_for(
            load,
            manifest,
            Vec::new(),
            coverage::not_evaluated(label.as_deref()),
            false,
        );
    }
    let declares_sequencing = *state.declares_sequencing.lock().unwrap();
    let store = state.session.lock().unwrap();
    let events = store.events();
    let truncated = events
        .iter()
        .any(|e| e.kind == session::EventKind::CaptureTruncated);
    let scoped = session::current_attempt(events);
    let runtime = runtime::check(scoped, version, mastery, truncated);
    let mut coverage = coverage::compute_coverage(scoped, version);
    if declares_sequencing {
        coverage::note_sequencing(&mut coverage); // FR-S20-08
    }
    verdict_for(load, manifest, runtime, coverage, session::launched(scoped))
}

/// Assemble the coverage-qualified verdict. The tier is over every finding
/// observed — static (ingest + manifest) AND runtime — so it can never headline
/// "conformant" while any error goes unmentioned in the panel, including an ingest
/// error on a failed extraction (Prime Directive 1). Coverage stays runtime-scoped:
/// it describes what the *session* exercised. Pure, so it is unit-tested directly.
fn verdict_for(
    load_findings: Vec<Finding>,
    manifest_findings: Vec<Finding>,
    runtime_findings: Vec<Finding>,
    coverage: coverage::Coverage,
    launched: bool,
) -> rules::Verdict {
    let mut all = load_findings;
    all.extend(manifest_findings);
    all.extend(runtime_findings);
    rules::Verdict {
        tier: rules::verdict_tier(&all, launched),
        coverage,
    }
}

/// Build the report from `AppState` (FR-REP-*): assemble the inputs under-lock
/// (same pattern as `get_verdict`), then build off-lock. The command is the only
/// clock reader, so `build_report` stays pure (FR-VAL-07). `request` is the
/// FR-REP-03 scope selection; omitted ⇒ the default (current attempt + static
/// findings, no embedded logs).
fn report_from_state(
    state: &tauri::State<'_, AppState>,
    request: Option<report::ScopeRequest>,
) -> Result<report::Report, String> {
    let version = scorm_version(state);
    let mastery = *state.launch_mastery_score.lock().unwrap();
    let Some(package) = state.current_package.lock().unwrap().clone() else {
        return Err("no package is loaded".to_string());
    };
    let manifest_findings = state.manifest_findings.lock().unwrap().clone();
    let declares_sequencing = *state.declares_sequencing.lock().unwrap();
    let events = state.session.lock().unwrap().events().to_vec();
    let inputs = report::ReportInputs {
        package,
        manifest_findings,
        events,
        version,
        mastery,
        declares_sequencing,
        request: request.unwrap_or_default(),
    };
    let now = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string());
    Ok(report::build_report(&inputs, &now))
}

/// Export the conformance report as a self-describing, versioned JSON document
/// (FR-REP-01). The returned string is what the UI writes to disk (file I/O stays
/// in the UI, keeping the shell thin).
#[tauri::command]
fn export_report_json(
    state: tauri::State<'_, AppState>,
    request: Option<report::ScopeRequest>,
) -> Result<String, String> {
    let report = report_from_state(&state, request)?;
    serde_json::to_string_pretty(&report).map_err(|err| err.to_string())
}

/// Ask the user where to save the report and write it there (FR-REP-03). Returns
/// whether it was saved (`false` when the user cancelled). The dialog is opened here,
/// not in the inspector, so no caller can name a path: the only place this can write is
/// the one the user just picked. Async because a blocking dialog must not run on the
/// main thread. `format` is `"html"` or (default) `"json"`.
#[tauri::command]
async fn save_report(
    window: tauri::Window,
    state: tauri::State<'_, AppState>,
    format: String,
    request: Option<report::ScopeRequest>,
) -> Result<bool, String> {
    let extension = if format == "html" { "html" } else { "json" };
    let package_name = match state.current_package.lock().unwrap().as_ref() {
        Some(package) => package.name.clone(),
        None => return Err("no package is loaded".to_string()),
    };
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_file_name(report_file_name(&package_name, extension))
        .add_filter(extension.to_uppercase(), &[extension])
        .blocking_save_file();
    let Some(picked) = picked else {
        return Ok(false);
    };
    let path = picked.into_path().map_err(|err| err.to_string())?;
    let report = report_from_state(&state, request)?;
    let contents = if extension == "html" {
        report::render_html(&report)
    } else {
        serde_json::to_string_pretty(&report).map_err(|err| err.to_string())?
    };
    std::fs::write(&path, contents)
        .map_err(|err| format!("could not write {}: {err}", path.display()))?;
    Ok(true)
}

/// The suggested file name for a report: the package's name without `.zip`, then
/// `.report.<extension>`.
fn report_file_name(package_name: &str, extension: &str) -> String {
    let stem = Path::new(package_name)
        .extension()
        .filter(|ext| ext.eq_ignore_ascii_case("zip"))
        .map_or(package_name, |ext| {
            &package_name[..package_name.len() - ext.len() - 1]
        });
    format!("{stem}.report.{extension}")
}

/// The action the inspector runs for a menu item (FR-APP-01): the menu emits it in a
/// "menu" event, and the inspector runs the same handler as the matching button. The
/// two export items save the report as HTML or JSON, like the Conformance pane's
/// Export HTML and Export JSON buttons (FR-REP-01/02). `None` for items the inspector
/// doesn't handle.
fn menu_action(id: &str) -> Option<&'static str> {
    match id {
        "menu-open" => Some("open"),
        "menu-export-html" => Some("export-html"),
        "menu-export-json" => Some("export-json"),
        "menu-about" => Some("about"),
        "menu-register-zip" => Some("register-zip"),
        _ => None,
    }
}

/// The recent-packages list, newest first (FR-ING-07). Empty if none / unreadable.
#[tauri::command]
fn get_recent(app: tauri::AppHandle) -> Vec<recent::RecentPackage> {
    match app.path().app_config_dir() {
        Ok(dir) => recent::load(&dir),
        Err(_) => Vec::new(),
    }
}

/// Record a just-loaded package in the recent list (FR-ING-07) and return the new
/// list. Paths only — no package content is stored.
#[tauri::command]
fn record_recent(
    app: tauri::AppHandle,
    entry: recent::RecentPackage,
) -> Vec<recent::RecentPackage> {
    #[cfg(target_os = "macos")]
    let entry = recent::RecentPackage {
        bookmark: mac::bookmark(&entry.path),
        ..entry
    };
    match app.path().app_config_dir() {
        Ok(dir) => recent::record(&dir, entry),
        Err(_) => Vec::new(),
    }
}

/// Whether a path still exists — so reopening a moved/deleted recent package can
/// show a non-fatal "file no longer exists" notice rather than a failed load
/// (FR-ING-07 acceptance).
#[tauri::command]
fn file_exists(path: String) -> bool {
    Path::new(&path).exists()
}

/// The CMI data-model tree projected from the captured calls (FR-UI-03).
#[tauri::command]
fn get_cmi_model(state: tauri::State<'_, AppState>) -> Vec<cmi::CmiElement> {
    let version = scorm_version(&state);
    cmi::project(state.session.lock().unwrap().events(), version)
}

/// The LMS-accumulated `total_time` for the current attempt (SES-05), or `None`
/// if no `session_time` was reported (or it isn't a fixed-length duration).
#[tauri::command]
fn get_total_time(state: tauri::State<'_, AppState>) -> Option<cmi::TotalTime> {
    cmi::total_time(state.session.lock().unwrap().events())
}

/// Resume state to seed the next launch if the last attempt suspended (SES-05),
/// or `None` for a fresh attempt.
#[tauri::command]
fn get_resume_state(state: tauri::State<'_, AppState>) -> Option<cmi::ResumeState> {
    cmi::resume_state(state.session.lock().unwrap().events())
}

/// Read `imsmanifest.xml`, bounding the read so a pathological manifest can't
/// exhaust memory, and decode it from UTF-8 or UTF-16 (`xmltext`). Read failure,
/// over-size, and undecodable bytes all become findings, never a panic (Prime
/// Directive 2).
// A single Finding by value is fine on this cold error path (cf. ingest.rs).
#[allow(clippy::result_large_err)]
fn read_manifest_capped(path: &Path) -> Result<xmltext::XmlText, Finding> {
    use std::io::Read;
    // Generous vs. any real manifest (KBs–low MBs); bounds memory on bad input.
    const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
    let unreadable = |detail: String| {
        Finding::new(manifest::RULE_MANIFEST_UNREADABLE, Severity::Error, detail)
            .with_location(Location::file("imsmanifest.xml"))
    };
    let file = std::fs::File::open(path)
        .map_err(|err| unreadable(format!("could not read imsmanifest.xml: {err}")))?;
    let mut buf = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|err| unreadable(format!("could not read imsmanifest.xml: {err}")))?;
    if buf.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(Finding::new(
            manifest::RULE_MANIFEST_TOO_LARGE,
            Severity::Error,
            format!("imsmanifest.xml exceeds the {MAX_MANIFEST_BYTES}-byte parse limit"),
        )
        .with_location(Location::file("imsmanifest.xml")));
    }
    xmltext::decode(&buf, true).map_err(|why| {
        unreadable(format!(
            "imsmanifest.xml could not be read as text: {why}. Conformica reads manifests in \
             UTF-8 and UTF-16, the two encodings XML requires every parser to read"
        ))
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Dev surface (FR-CNF-01): `conformica --list-rules` prints the declared rule
    // registry as JSON and exits, without standing up the window — the enumerable
    // view of the catalog for tooling and review.
    if std::env::args_os().any(|a| a == "--list-rules") {
        let json = serde_json::to_string_pretty(rules::rules()).expect("rule registry serializes");
        println!("{json}");
        return;
    }

    let inspector_key =
        Arc::new(InspectorKey::generate().expect("the operating system provides random bytes"));

    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.plugin(webrtc::off());

    let app = builder
        // Managed here, not in `setup`, so it is there before the window can ask for it.
        .manage(inspector_key.clone())
        .manage(OpenedFile::from_args(std::env::args_os().skip(1)))
        .plugin(tauri_plugin_dialog::init())
        // Refuse navigations that would replace the inspector with an external
        // origin, and bring the inspector back if a course page replaces it — the
        // activated cross-origin top-nav write a hostile SCO could otherwise perform
        // (FR-LCH-02b; see nav.rs, and the 2026-06-10 and 2026-12-24 entries in
        // docs/decisions.md).
        .plugin(nav::guard())
        // Serve the active package's extracted files on the `content` scheme — a
        // distinct origin from the inspector's `tauri://` (FR-LCH-01; see the
        // 2026-06-08 SPIKE in docs/decisions.md). Reads happen off the UI thread.
        .register_asynchronous_uri_scheme_protocol("content", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let root = {
                    let state = app.state::<AppState>();
                    let current = state.current.lock().unwrap();
                    current.as_ref().map(|ws| ws.path().to_path_buf())
                };
                let response = match root {
                    Some(root) => content::serve(&root, &request),
                    None => tauri::http::Response::builder()
                        .status(tauri::http::StatusCode::NOT_FOUND)
                        .body(Vec::new())
                        .unwrap(),
                };
                responder.respond(response);
            });
        })
        .setup(|app| {
            // Clear any temp workspaces left by a crashed run (FR-ING-02), and hold on to
            // the sign that keeps another Conformica from clearing this one's.
            if let Ok(in_use) = ingest::sweep_orphan_workspaces() {
                app.manage(in_use);
            }
            app.manage(AppState::default());
            #[cfg(target_os = "macos")]
            if let Ok(dir) = app.path().app_config_dir() {
                mac::regain_recent_access(&dir);
            }

            // Bind the loopback server up front so its port is known before the
            // webview loads, then serve it on Tauri's async runtime. It never
            // binds a non-loopback interface (FR-APP-02).
            //
            // Not in the App Sandbox: listening needs an entitlement there, and Apple's
            // review refuses one that the app has no use for yet. Phase 2 brings the use.
            #[cfg(target_os = "macos")]
            if mac::sandboxed() {
                app.manage(ServerState { port: None });
                return Ok(());
            }
            let listener = server::bind_loopback()?;
            let port = Some(listener.local_addr()?.port());
            app.manage(ServerState { port });
            tauri::async_runtime::spawn(async move {
                if let Err(err) = server::serve(listener).await {
                    eprintln!("conformica: embedded server stopped: {err}");
                }
            });
            Ok(())
        })
        // Native menus (FR-APP-01): File (open, export as HTML or JSON[, quit]), Edit
        // (text shortcuts), Tools (opt-in .zip file-association), Help (about). Items
        // emit a single "menu" event the inspector dispatches to the same actions as the UI
        // buttons. On macOS a proper application menu (with our About, Services,
        // Hide, and Quit) leads the bar — without it the first submenu would occupy
        // the app-menu slot and the menu would look non-native (the #23 gap).
        .menu(|app| {
            use tauri::menu::{IsMenuItem, MenuBuilder, SubmenuBuilder};

            // File — on macOS Quit lives in the application menu, not here.
            let file = SubmenuBuilder::new(app, "File")
                .text("menu-open", "Open package...")
                .separator()
                .text("menu-export-html", "Export report as HTML...")
                .text("menu-export-json", "Export report as JSON...");
            #[cfg(not(target_os = "macos"))]
            let file = file.separator().quit();
            let file = file.build()?;

            // Predefined edit items so text inputs (e.g. the learner editor) get the
            // standard shortcuts — overriding the menu drops the default Edit menu.
            let edit = SubmenuBuilder::new(app, "Edit")
                .undo()
                .redo()
                .separator()
                .cut()
                .copy()
                .paste()
                .select_all()
                .build()?;
            let tools = SubmenuBuilder::new(app, "Tools")
                .text("menu-register-zip", "Register \"Open With\" for .zip...")
                .build()?;

            // macOS application menu (bold, app-named, first): our About (the custom
            // license dialog), the standard Services/Hide/Show-All, and Quit.
            #[cfg(target_os = "macos")]
            let app_menu = SubmenuBuilder::new(app, "Conformica")
                .text("menu-about", "About Conformica")
                .text("menu-privacy", "Privacy Policy")
                .separator()
                .services()
                .separator()
                .hide()
                .show_all()
                .separator()
                .quit()
                .build()?;

            // Help carries About only off macOS (it's in the app menu there).
            #[cfg(not(target_os = "macos"))]
            let help = SubmenuBuilder::new(app, "Help")
                .text("menu-about", "About Conformica")
                .build()?;

            #[cfg(target_os = "macos")]
            let items: Vec<&dyn IsMenuItem<_>> = vec![&app_menu, &file, &edit, &tools];
            #[cfg(not(target_os = "macos"))]
            let items: Vec<&dyn IsMenuItem<_>> = vec![&file, &edit, &tools, &help];
            MenuBuilder::new(app).items(&items).build()
        })
        .on_menu_event(|app, event| {
            #[cfg(target_os = "macos")]
            if event.id().as_ref() == "menu-privacy" {
                return mac::open_privacy_policy();
            }
            if let Some(action) = menu_action(event.id().as_ref()) {
                let _ = app.emit("menu", action);
            }
        })
        // Every command goes through the inspector-key check (FR-LCH-02a): a course
        // page that reaches Tauri's bridge gets a refusal, not a command.
        .invoke_handler(inspector::guard(
            inspector_key,
            tauri::generate_handler![
                claim_inspector_key,
                server_port,
                server_health,
                load_package,
                current_package,
                get_manifest,
                resolve_nav,
                nav_validity,
                content_origin,
                start_scorm_session,
                record_scorm_events,
                reset_session,
                force_kill,
                session_closed,
                get_session_events,
                get_session_events_since,
                get_session_findings,
                get_session_history,
                get_rules,
                get_verdict,
                get_cmi_model,
                get_total_time,
                get_resume_state,
                export_report_json,
                save_report,
                get_recent,
                record_recent,
                file_exists,
                about_info,
                register_open_with,
                take_opened_file
            ],
        ))
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|handle, event| {
        // macOS hands files over as an event, also while the app is running (FR-APP-01).
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = &event {
            if let Some(path) = urls.iter().find_map(|url| url.to_file_path().ok()) {
                handle.state::<OpenedFile>().set(&path);
                let _ = handle.emit(opened::OPENED_EVENT, ());
            }
        }
        // Tauri exits via process::exit, which skips destructors — drop the live
        // workspace on exit so its extracted files are removed (FR-ING-02, NFR-01).
        // Quit in the macOS menu (Cmd+Q) sends only `Exit`.
        if let tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<AppState>() {
                let _ = state.current.lock().unwrap().take();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Extract `fixtures/<name>` through the real zip path, as a load does.
    fn extracted(name: &str) -> ingest::Workspace {
        let zip = testsupport::build_fixture_zip(name);
        let (ws, findings) = ingest::extract_zip(zip.path()).expect("fixture extracts");
        assert!(findings.is_empty(), "{name}: {findings:?}");
        ws
    }

    /// Re-save an extracted package's UTF-16 manifest as UTF-8, declaration included.
    fn resave_manifest_as_utf8(root: &Path) {
        let path = root.join("imsmanifest.xml");
        let decoded = xmltext::decode(&std::fs::read(&path).unwrap(), true).unwrap();
        assert_ne!(decoded.encoding, xmltext::Encoding::Utf8);
        let text = decoded
            .text
            .replacen("encoding=\"UTF-16\"", "encoding=\"UTF-8\"", 1);
        std::fs::write(&path, text).unwrap();
    }

    #[test]
    fn a_utf16_manifest_is_checked_exactly_like_the_same_manifest_in_utf8() {
        // FR-VAL-01: XML 1.0 §4.3.3 requires every parser to read UTF-16, so a
        // UTF-16 manifest gives the same tree, launch target and findings as the
        // same manifest in UTF-8. Both byte orders, from real packages.
        for (name, title) in [
            (
                "scorm2004/utf16",
                "Conformica UTF-16 Manifest Course (Café, Ü, 日本)",
            ),
            (
                "scorm12/utf16-be",
                "Conformica UTF-16 Big-Endian Manifest (Café)",
            ),
        ] {
            let ws = extracted(name);
            let utf16 = parse_manifest_at(ws.path());
            let manifest = utf16.manifest.as_ref().expect("the UTF-16 manifest parses");
            assert_eq!(manifest.organizations[0].title.as_deref(), Some(title));
            assert!(utf16.default_launch.is_some(), "{name}");
            assert!(
                utf16.findings.iter().all(|f| f.severity != Severity::Error),
                "{name}: {:?}",
                utf16.findings
            );

            resave_manifest_as_utf8(ws.path());
            let utf8 = parse_manifest_at(ws.path());
            assert_eq!(
                serde_json::to_value(&utf16).unwrap(),
                serde_json::to_value(&utf8).unwrap(),
                "{name}: UTF-16 and UTF-8 must check the same"
            );
        }
        // The UTF-16 course is the three-lesson walk of scorm2004/multi-sco.
        let ws = extracted("scorm2004/utf16");
        let lessons: Vec<_> =
            flow::flow_items(parse_manifest_at(ws.path()).manifest.as_ref().unwrap())
                .into_iter()
                .map(|item| item.identifier)
                .collect();
        assert_eq!(lessons, ["sco-1", "sco-2", "sco-3"]);
    }

    #[test]
    fn a_declaration_that_contradicts_the_bytes_is_an_error_but_the_manifest_is_still_checked() {
        // The editor case: saved as UTF-16 ("Unicode"), declaration still UTF-8. XML
        // 1.0 §4.3.3 calls it a fatal error, so strict parsers reject it; Conformica
        // says so, and still checks and launches what the bytes say.
        let ws = extracted("scorm12/encoding-mismatch");
        let result = parse_manifest_at(ws.path());
        assert!(result.manifest.is_some());
        assert!(result.default_launch.is_some());
        let mismatch: Vec<_> = result
            .findings
            .iter()
            .filter(|f| f.rule_id == manifest::RULE_ENCODING_MISMATCH)
            .collect();
        assert_eq!(mismatch.len(), 1, "{:?}", result.findings);
        assert_eq!(mismatch[0].severity, Severity::Error);
        assert_eq!(mismatch[0].citation.as_deref(), Some("[XML] 1.0 §4.3.3"));
        assert!(
            mismatch[0].message.contains("encoding=\"UTF-8\""),
            "{}",
            mismatch[0].message
        );
        let others: Vec<_> = result
            .findings
            .iter()
            .filter(|f| f.rule_id != manifest::RULE_ENCODING_MISMATCH)
            .map(|f| f.rule_id.clone())
            .collect();
        let minimal = parse_manifest_at(extracted("scorm12/minimal").path());
        let minimal: Vec<_> = minimal.findings.iter().map(|f| f.rule_id.clone()).collect();
        assert_eq!(others, minimal, "only the encoding finding is new");

        let coverage = coverage::compute_coverage(&[], "12");
        let verdict = verdict_for(Vec::new(), result.findings, Vec::new(), coverage, true);
        assert_eq!(verdict.tier, rules::VerdictTier::NonConformant);

        // Saved as UTF-8, the encoding its declaration names, it is clean.
        resave_manifest_as_utf8(ws.path());
        let fixed = parse_manifest_at(ws.path());
        assert!(fixed
            .findings
            .iter()
            .all(|f| f.rule_id != manifest::RULE_ENCODING_MISMATCH));
    }

    #[test]
    fn a_manifest_that_is_neither_utf8_nor_utf16_is_unreadable_with_a_clear_reason() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("imsmanifest.xml"),
            b"<manifest>\xE9</manifest>",
        )
        .unwrap();
        let result = parse_manifest_at(dir.path());
        assert!(result.manifest.is_none());
        assert_eq!(result.findings.len(), 1);
        let finding = &result.findings[0];
        assert_eq!(finding.rule_id, manifest::RULE_MANIFEST_UNREADABLE);
        assert!(
            finding.message.contains("not valid UTF-8"),
            "{}",
            finding.message
        );
        assert!(
            finding.message.contains("UTF-8 and UTF-16"),
            "{}",
            finding.message
        );
    }

    #[test]
    fn verdict_folds_load_findings_so_a_failed_extraction_is_non_conformant() {
        // The verdict tier must include the load's ingest findings, so a corrupt
        // package (which never updates current_package) can't headline "conformant"
        // while its ING-* error is shown (Prime Directive 1).
        let load = vec![Finding::new(
            ingest::RULE_ARCHIVE_CORRUPT,
            Severity::Error,
            "corrupt zip",
        )];
        let coverage = coverage::compute_coverage(&[], "12");
        let verdict = verdict_for(load, Vec::new(), Vec::new(), coverage, false);
        assert_eq!(verdict.tier, rules::VerdictTier::NonConformant);

        // And with nothing wrong anywhere, it is conformant once a lesson has run, and not
        // before.
        let clean = |launched| {
            verdict_for(
                Vec::new(),
                Vec::new(),
                Vec::new(),
                coverage::compute_coverage(&[], "12"),
                launched,
            )
            .tier
        };
        assert_eq!(clean(true), rules::VerdictTier::Conformant);
        assert_eq!(clean(false), rules::VerdictTier::NotTested);
    }

    #[test]
    fn a_failed_extraction_records_an_error_finding_for_the_verdict() {
        // End-to-end: a non-zip input fails extraction and yields an Error finding —
        // exactly what load_findings folds into the verdict above.
        let dir = std::env::temp_dir().join(format!("conformica-failtest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("not-a-zip.zip");
        std::fs::write(&path, b"definitely not a zip archive").unwrap();
        let outcome = ingest_package(path);
        assert!(outcome.workspace.is_none(), "extraction must fail");
        let findings = rules::attributed(outcome.result.findings);
        assert!(findings.iter().any(|f| f.severity == Severity::Error));
        assert_eq!(
            rules::verdict_tier(&findings, false),
            rules::VerdictTier::NonConformant
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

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
    fn ingest_package_loads_a_clean_scorm_2004_fixture() {
        let zip = crate::testsupport::build_fixture_zip("scorm2004/minimal");
        let outcome = ingest_package(zip.path().to_path_buf());

        assert!(outcome.workspace.is_some());
        assert_eq!(
            outcome.result.label.as_deref(),
            Some("SCORM 2004 4th Edition")
        );
        assert!(
            !outcome
                .result
                .findings
                .iter()
                .any(|f| matches!(f.severity, findings::Severity::Error)),
            "a clean minimal 2004 package has no error findings"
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

    #[test]
    fn the_file_menu_exports_the_report_as_html_or_as_json() {
        // FR-APP-01, FR-REP-01/02: each export item asks the inspector for its own
        // format; the inspector maps these actions to the pane's two export buttons.
        assert_eq!(menu_action("menu-export-html"), Some("export-html"));
        assert_eq!(menu_action("menu-export-json"), Some("export-json"));
        assert_eq!(menu_action("menu-open"), Some("open"));
        assert_eq!(menu_action("menu-export"), None); // the old item is gone
        assert_eq!(menu_action("menu-privacy"), None); // macOS opens it in Rust
    }

    #[test]
    fn report_file_name_replaces_only_a_zip_extension() {
        assert_eq!(report_file_name("course.zip", "json"), "course.report.json");
        assert_eq!(
            report_file_name("My.Course.ZIP", "html"),
            "My.Course.report.html"
        );
        assert_eq!(report_file_name("course", "json"), "course.report.json");
        assert_eq!(report_file_name("v1.2", "json"), "v1.2.report.json");
    }
}

/// FR-LCH-02a end to end, over Tauri's own IPC dispatch and a mock window.
/// On Windows it needs tauri-build 2.8 or later, which gives test binaries the app's
/// Windows manifest; without it they don't start.
#[cfg(test)]
mod ipc_tests {
    use super::*;

    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};

    // The two origins as each system's webview writes them (`content_origin`).
    const INSPECTOR_URL: &str = if cfg!(windows) {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    };
    const COURSE_URL: &str = if cfg!(windows) {
        "http://content.localhost/index.html"
    } else {
        "content://localhost/index.html"
    };
    const OPENED: &str = if cfg!(windows) {
        r"C:\packages\opened.zip"
    } else {
        "/packages/opened.zip"
    };

    /// The app's own handler and state behind the mock runtime, with the `content`
    /// scheme registered as `run` does. Commands that need the real runtime's
    /// `AppHandle` can't be mounted here; the check sits in front of all of them alike.
    fn mock_window(guarded: bool) -> (tauri::App<MockRuntime>, tauri::WebviewWindow<MockRuntime>) {
        let key = Arc::new(InspectorKey::generate().unwrap());
        let builder = mock_builder()
            .register_uri_scheme_protocol("content", |_ctx, _request| {
                tauri::http::Response::new(Vec::<u8>::new())
            })
            .manage(AppState::default())
            .manage(OpenedFile::from_args([OPENED.into()]))
            .manage(key.clone());
        let commands: Box<dyn Fn(tauri::ipc::Invoke<MockRuntime>) -> bool + Send + Sync> =
            Box::new(tauri::generate_handler![
                claim_inspector_key,
                load_package,
                current_package,
                file_exists,
                take_opened_file
            ]);
        let builder = if guarded {
            builder.invoke_handler(inspector::guard(key, commands))
        } else {
            builder.invoke_handler(commands)
        };
        let app = builder.build(mock_context(noop_assets())).unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        (app, window)
    }

    fn call(
        window: &tauri::WebviewWindow<MockRuntime>,
        from: &str,
        key: Option<&str>,
        command: &str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value, serde_json::Value> {
        let mut headers = tauri::http::HeaderMap::new();
        if let Some(key) = key {
            headers.insert("x-conformica-inspector", key.parse().unwrap());
        }
        tauri::test::get_ipc_response(
            window,
            tauri::webview::InvokeRequest {
                cmd: command.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: from.parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(args),
                headers,
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .map(|body| body.deserialize().unwrap())
    }

    #[test]
    fn tauri_alone_lets_a_content_page_call_commands() {
        // Why the inspector key exists. If this starts failing, Tauri has begun to tell
        // the content origin from the app's own, and the reasoning in `inspector` needs
        // another look.
        let (_app, window) = mock_window(false);
        let args = serde_json::json!({ "path": "nowhere" });
        assert_eq!(
            call(&window, COURSE_URL, None, "file_exists", args),
            Ok(serde_json::json!(false))
        );
    }

    #[test]
    fn a_course_page_cannot_call_commands_but_the_inspector_can() {
        let (_app, window) = mock_window(true);
        let nothing = serde_json::json!({});

        // The inspector claims its key before a package is open, then loads one.
        let key = call(
            &window,
            INSPECTOR_URL,
            None,
            "claim_inspector_key",
            nothing.clone(),
        )
        .unwrap();
        let key = key.as_str().unwrap();
        let zip = crate::testsupport::build_fixture_zip("scorm12/minimal");
        let load = serde_json::json!({ "path": zip.path() });
        let loaded = call(
            &window,
            INSPECTOR_URL,
            Some(key),
            "load_package",
            load.clone(),
        )
        .unwrap();
        assert_eq!(loaded["label"], "SCORM 1.2");

        // Now course content may run. From any URL, without the key or with a wrong one,
        // every command is refused, and the key is no longer handed out.
        for from in [COURSE_URL, INSPECTOR_URL] {
            for wrong in [None, Some("0000")] {
                for (command, args) in [
                    ("load_package", load.clone()),
                    ("file_exists", load.clone()),
                    ("current_package", nothing.clone()),
                    ("take_opened_file", nothing.clone()),
                    ("claim_inspector_key", nothing.clone()),
                ] {
                    assert!(
                        call(&window, from, wrong, command, args).is_err(),
                        "{command} answered {from} with key {wrong:?}"
                    );
                }
            }
        }

        // The inspector still works, also after a reload, when it sends the key it kept.
        let current = call(
            &window,
            INSPECTOR_URL,
            Some(key),
            "current_package",
            nothing.clone(),
        )
        .unwrap();
        assert_eq!(current["label"], "SCORM 1.2");

        // Only the inspector gets the path the system opened the app with, and only once.
        for expected in [serde_json::json!(OPENED), serde_json::Value::Null] {
            let opened = call(
                &window,
                INSPECTOR_URL,
                Some(key),
                "take_opened_file",
                nothing.clone(),
            );
            assert_eq!(opened, Ok(expected));
        }
    }
}
