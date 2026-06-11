//! Coverage statement (FR-CNF-03): every verdict is qualified by what was
//! actually exercised versus not, so a verdict is never a blanket "conformant".
//! Feature-level granularity — which rule areas ran, which major CMI data-model
//! groups the content touched, and honest notices about what wasn't. Derived
//! deterministically (sorted) for byte-reproducibility (FR-VAL-07 / CNF-05).

use std::collections::BTreeSet;

use serde::Serialize;

use crate::session::{EventKind, SessionEvent};

/// Major optional CMI groups whose (non-)use we report at feature granularity.
/// `core` is mandatory, so it's reported as exercised, never as untested.
const OPTIONAL_GROUPS: &[&str] = &["comments", "interactions", "objectives"];

/// The verbatim FR-S20-08 honesty notice. Phase 1 does not execute IMS Simple
/// Sequencing (rollup, limit conditions, rule evaluation), so a package that
/// *declares* sequencing is told its sequencing was not exercised — navigation is
/// tested flow-only. The exact text is part of the contract (a test asserts it).
pub const SEQUENCING_NOTICE: &str =
    "sequencing declared but not exercised — navigation tested in flow-only mode";

/// Add the sequencing-not-exercised notice (FR-S20-08) to a coverage statement, for
/// a package that declares IMS Simple Sequencing. Kept out of `compute_coverage`
/// because that takes only the event stream; the declaration comes from the
/// manifest, known to the caller.
pub fn note_sequencing(coverage: &mut Coverage) {
    coverage.notices.push(SEQUENCING_NOTICE.to_string());
}

/// Coverage for a package Conformica did NOT run a SCORM conformance evaluation on —
/// a recognized-but-unsupported format (`label = Some("cmi5")`), an unrecognized one,
/// or one it couldn't open (`label = None`). No SCORM areas ran, so the verdict
/// (Indeterminate for an un-evaluatable format; the findings carry the specifics) is
/// honestly qualified rather than dressed in SCORM-framed coverage that never
/// happened (FR-CNF-03 / Prime Directive 1). Used by `get_verdict`/`build_report`
/// whenever the package is not a supported SCORM package.
pub fn not_evaluated(label: Option<&str>) -> Coverage {
    let notice = match label {
        Some(fmt) => format!(
            "Conformica recognized {fmt} but does not evaluate it in Phase 1 (SCORM 1.2 / 2004 only) — no SCORM conformance was assessed; see the findings."
        ),
        None => "Conformica did not assess SCORM conformance for this package — it is not a recognized, supported SCORM package (see the findings).".to_string(),
    };
    Coverage {
        areas_run: Vec::new(),
        groups_exercised: Vec::new(),
        groups_untested: Vec::new(),
        notices: vec![notice],
        session_count: 0,
    }
}

/// What a verdict's scope actually exercised (FR-CNF-03).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Coverage {
    /// Rule areas evaluated (e.g. "manifest validation", "SCORM 2004 runtime").
    pub areas_run: Vec<String>,
    /// Major data-model groups the content successfully exercised — read or wrote
    /// (a rejected write or failed read doesn't count). "What the content touched"
    /// per FR-CNF-03; broader than the data-model view, which shows written values.
    pub groups_exercised: Vec<String>,
    /// Major optional groups available but not exercised — the honest "untested".
    pub groups_untested: Vec<String>,
    /// Notices about what wasn't exercised or doesn't apply.
    pub notices: Vec<String>,
    /// Sessions (launches) in the evaluated scope.
    pub session_count: usize,
}

/// Feature-level coverage for the given scope (FR-CNF-03). `events` is already
/// scoped by the caller — `current_attempt` for the live verdict, or the selected
/// sessions for a subset report (SES-04); the function does not re-scope. `version`
/// is `"12"` or `"2004"`. Manifest validation always ran (a package is loaded); the
/// SCORM runtime counts as exercised only if the content made API calls — so a
/// SCO that only calls Initialize/Terminate shows an untouched data model.
pub fn compute_coverage(events: &[SessionEvent], version: &str) -> Coverage {
    let calls: Vec<&SessionEvent> = events
        .iter()
        .filter(|e| e.kind == EventKind::ScormCall)
        .collect();

    let mut areas_run = vec!["manifest validation".to_string()];
    if !calls.is_empty() {
        areas_run.push(format!("SCORM {version} runtime"));
    }

    let mut exercised: BTreeSet<&'static str> = BTreeSet::new();
    for e in &calls {
        // A group counts as exercised when the content SUCCESSFULLY touched it —
        // read or wrote (FR-CNF-03 is "what the content exercised"). A rejected
        // write or a failed read (non-zero error) didn't touch it and would only
        // overstate coverage. This is broader than the data-model view, which shows
        // written values — a read with no stored value still exercised the element.
        if e.error_code.as_deref().unwrap_or("0") != "0" {
            continue;
        }
        if let Some(group) = e.args.first().and_then(|el| group_of(el)) {
            exercised.insert(group);
        }
    }
    let groups_exercised: Vec<String> = exercised.iter().map(|g| g.to_string()).collect();
    let groups_untested: Vec<String> = OPTIONAL_GROUPS
        .iter()
        .filter(|g| !exercised.contains(*g))
        .map(|g| g.to_string())
        .collect();

    let mut notices = Vec::new();
    if calls.is_empty() {
        notices.push("no runtime session captured — the content made no API calls".to_string());
    } else if exercised.is_empty() {
        notices.push("the content made API calls but exercised no data model".to_string());
    }
    notices.push("cmi5, xAPI, and AICC are not applicable to a SCORM package".to_string());

    let session_count = calls
        .iter()
        .map(|e| e.session_id)
        .collect::<BTreeSet<_>>()
        .len();

    Coverage {
        areas_run,
        groups_exercised,
        groups_untested,
        notices,
        session_count,
    }
}

/// The major data-model group an element belongs to (feature granularity).
/// `None` for non-CMI args (e.g. an empty-string element).
fn group_of(element: &str) -> Option<&'static str> {
    if element.starts_with("cmi.interactions") {
        Some("interactions")
    } else if element.starts_with("cmi.objectives") {
        Some("objectives")
    } else if element.starts_with("cmi.comments") {
        Some("comments")
    } else if element.starts_with("cmi.") {
        Some("core")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{ScormCall, SessionStore};

    fn set(element: &str) -> ScormCall {
        ScormCall {
            function: "LMSSetValue".to_string(),
            args: vec![element.to_string(), "x".to_string()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    fn coverage_of(calls: Vec<ScormCall>, version: &str) -> Coverage {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls);
        compute_coverage(store.events(), version)
    }

    #[test]
    fn a_core_only_session_marks_optional_groups_untested() {
        let c = coverage_of(
            vec![set("cmi.core.lesson_status"), set("cmi.core.score.raw")],
            "12",
        );
        assert_eq!(c.areas_run, vec!["manifest validation", "SCORM 12 runtime"]);
        assert_eq!(c.groups_exercised, vec!["core"]);
        assert_eq!(
            c.groups_untested,
            vec!["comments", "interactions", "objectives"]
        );
        assert_eq!(c.session_count, 1);
    }

    #[test]
    fn exercised_groups_are_detected_and_dropped_from_untested() {
        let c = coverage_of(
            vec![
                set("cmi.interactions.0.id"),
                set("cmi.objectives.0.id"),
                set("cmi.completion_status"),
            ],
            "2004",
        );
        assert_eq!(
            c.groups_exercised,
            vec!["core", "interactions", "objectives"]
        );
        assert_eq!(c.groups_untested, vec!["comments"]);
        assert!(c.areas_run.contains(&"SCORM 2004 runtime".to_string()));
    }

    #[test]
    fn no_session_shows_an_untouched_data_model() {
        let c = compute_coverage(&[], "12");
        assert_eq!(c.areas_run, vec!["manifest validation"]); // runtime not exercised
        assert!(c.groups_exercised.is_empty());
        assert_eq!(c.session_count, 0);
        assert!(c.notices.iter().any(|n| n.contains("no runtime session")));
    }

    #[test]
    fn coverage_honors_the_caller_scope() {
        use crate::session::current_attempt;
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![set("cmi.interactions.0.id")]); // pre-reset
        store.record_reset();
        store.start_session();
        store.record_scorm(vec![set("cmi.core.lesson_status")]); // post-reset
                                                                 // Scoped to the current attempt (the live verdict's scope), the pre-reset
                                                                 // interactions use is not counted.
        let current = compute_coverage(current_attempt(store.events()), "12");
        assert_eq!(current.groups_exercised, vec!["core"]);
        assert!(current
            .groups_untested
            .contains(&"interactions".to_string()));
        // Over the whole log (an All-scope report), both attempts' use is counted —
        // the engine no longer collapses to the current attempt (SES-04).
        let all = compute_coverage(store.events(), "12");
        assert_eq!(all.groups_exercised, vec!["core", "interactions"]);
        assert_eq!(all.session_count, 2);
    }

    /// A GetValue read with the given error code.
    fn get(element: &str, error: &str) -> ScormCall {
        ScormCall {
            function: "GetValue".to_string(),
            args: vec![element.to_string()],
            return_value: Some(String::new()),
            error_code: Some(error.to_string()),
            timestamp_ms: 0,
        }
    }

    #[test]
    fn only_successful_calls_count_as_exercised() {
        // A rejected interaction write (401) and a failed comments read (404) did not
        // touch the model — both groups stay untested. But a SUCCESSFUL objectives
        // read (error 0) DID exercise objectives, even with nothing written there.
        let rejected_write = ScormCall {
            function: "SetValue".to_string(),
            args: vec!["cmi.interactions.0.id".to_string(), "x".to_string()],
            return_value: Some("false".to_string()),
            error_code: Some("401".to_string()),
            timestamp_ms: 0,
        };
        let c = coverage_of(
            vec![
                rejected_write,
                get("cmi.comments_from_learner.0.comment", "404"), // failed read
                get("cmi.objectives.0.id", "0"),                   // successful read
                set("cmi.core.lesson_status"),
            ],
            "2004",
        );
        assert_eq!(c.groups_exercised, vec!["core", "objectives"]);
        assert!(c.groups_untested.contains(&"interactions".to_string()));
        assert!(c.groups_untested.contains(&"comments".to_string()));
    }

    #[test]
    fn sequencing_notice_is_the_exact_fsd_text() {
        // FR-S20-08: the notice text is part of the contract.
        assert_eq!(
            SEQUENCING_NOTICE,
            "sequencing declared but not exercised — navigation tested in flow-only mode"
        );
        let mut c = compute_coverage(&[], "12");
        let before = c.notices.len();
        note_sequencing(&mut c);
        assert_eq!(c.notices.len(), before + 1);
        assert_eq!(c.notices.last().unwrap(), SEQUENCING_NOTICE);
    }
}
