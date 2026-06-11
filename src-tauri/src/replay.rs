//! CNF-05 replay determinism. A recorded session — the canonical event log a real
//! run would produce — is replayed through the conformance engine and must yield
//! byte-identical findings: proven against committed golden files and by replaying
//! twice. The recorded sessions double as end-to-end rule fixtures (S12-04/S20-04):
//! a clean reference session yields zero findings; a misbehaving one yields exactly
//! its golden finding set, so a rule that silently stops (or starts) firing is a
//! failed test, not a silent verdict change (Prime Directive 1 + FR-VAL-07). Run
//! in CI via `cargo test`. Regenerate goldens after an intended change with
//! `CONFORMICA_BLESS=1 cargo test --manifest-path src-tauri/Cargo.toml replay`.

#![cfg(test)]

use std::path::PathBuf;

use serde::Deserialize;

use crate::findings::Finding;
use crate::session::{current_attempt, EventKind, ScormCall, SessionStore};
use crate::{rules, runtime};

/// A recorded session: the SCORM version, the manifest masteryscore (for the
/// informational mastery-score analysis), and the ordered launch/marker steps.
#[derive(Deserialize)]
struct RecordedSession {
    version: String,
    #[serde(default)]
    mastery_score: Option<f64>,
    steps: Vec<Step>,
}

/// One step in a recorded session: a launch (its captured calls), a reset marker,
/// or a force-kill marker — exactly what the live store records.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    Session(Vec<ScormCall>),
    Reset,
    ForceKill,
}

/// The recorded-session fixtures, replayed and asserted against their goldens.
const FIXTURES: &[&str] = &[
    "clean-2004",
    "clean-12",
    "misbehaving-2004",
    "misbehaving-12",
    "multi-attempt",
];

fn sessions_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/sessions")
}

fn load(name: &str) -> RecordedSession {
    let path = sessions_dir().join(format!("{name}.session.json"));
    let json =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&json).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

/// Replay a recorded session through the real store and the engine — the same path
/// `get_session_findings` takes, so the fixtures exercise the production code.
fn replay(rec: &RecordedSession) -> Vec<Finding> {
    let mut store = SessionStore::default();
    for step in &rec.steps {
        match step {
            Step::Session(calls) => {
                store.start_session();
                store.record_scorm(calls.clone());
            }
            Step::Reset => {
                store.record_reset();
            }
            Step::ForceKill => {
                store.record_force_kill();
            }
        }
    }
    // Mirror the live `get_session_findings` path exactly: scope to the current
    // attempt, with the package-wide truncation flag (the engine no longer re-scopes
    // — SES-04), so the goldens stay the live verdict's findings.
    let events = store.events();
    let truncated = events.iter().any(|e| e.kind == EventKind::CaptureTruncated);
    rules::attributed(runtime::check(
        current_attempt(events),
        &rec.version,
        rec.mastery_score,
        truncated,
    ))
}

#[test]
fn recorded_sessions_match_their_golden_findings() {
    for name in FIXTURES {
        let findings = replay(&load(name));
        let actual = serde_json::to_string_pretty(&findings).expect("findings serialize");
        let golden_path = sessions_dir().join(format!("{name}.findings.json"));
        if std::env::var_os("CONFORMICA_BLESS").is_some() {
            std::fs::write(&golden_path, format!("{actual}\n")).expect("write golden");
            continue;
        }
        let golden = std::fs::read_to_string(&golden_path)
            .unwrap_or_else(|e| panic!("read golden {}: {e}", golden_path.display()));
        // The findings are byte-reproducible; a golden file's line-ending is not.
        // Normalize CRLF so a Windows / git-autocrlf checkout can't spuriously
        // "drift" from the LF the engine serializes (`.gitattributes` also pins
        // these to LF — this keeps the test correct regardless of git config).
        let golden = golden.replace("\r\n", "\n");
        assert_eq!(
            actual,
            golden.trim_end_matches('\n'),
            "findings for {name} drifted from its golden (re-bless with CONFORMICA_BLESS=1)"
        );
    }
}

#[test]
fn replay_is_byte_identical_across_runs() {
    for name in FIXTURES {
        let rec = load(name);
        let a = serde_json::to_string(&replay(&rec)).expect("serialize");
        let b = serde_json::to_string(&replay(&rec)).expect("serialize");
        assert_eq!(a, b, "replay of {name} is not deterministic");
    }
}

#[test]
fn clean_reference_sessions_yield_zero_findings() {
    // The S12-04/S20-04 exit criterion: a clean reference SCO yields no findings.
    for name in ["clean-2004", "clean-12"] {
        assert!(replay(&load(name)).is_empty(), "{name} should be clean");
    }
}
