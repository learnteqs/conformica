//! SCORM CMI data-model browser projection (FR-UI-03): the data-model tree
//! reconstructed from the captured `SetValue` calls — current value + ordered
//! write history per element. The LMS-side truth lives in scorm-again, but the
//! inspector projects the model from the canonical event stream so it survives a
//! webview reload and matches the exported report. Derived deterministically
//! (sorted by element path) for byte-reproducibility (FR-VAL-07).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::session::{current_attempt, SessionEvent};

/// One write to a CMI element, in stream order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CmiWrite {
    pub seq: u64,
    pub value: String,
}

/// A CMI element's current value and its write history.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CmiElement {
    pub element: String,
    /// Current value — the most recent successful write.
    pub value: String,
    pub writes: Vec<CmiWrite>,
}

/// `Set` is the only call that writes data; both spec spellings.
fn is_set(function: &str) -> bool {
    function == "LMSSetValue" || function == "SetValue"
}

/// Project successful `SetValue` calls into the data-model tree: one entry per
/// element (sorted by path), each with its current value and write history. A
/// write counts only if the LMS accepted it (error code "0") — a rejected write
/// (read-only / bad type) isn't data.
pub fn project(events: &[SessionEvent]) -> Vec<CmiElement> {
    // A reset starts a fresh attempt with an empty data model (SES-05); scope to
    // the events after the last reset so the browser reflects the current attempt.
    let events = current_attempt(events);
    let mut by_element: BTreeMap<&str, CmiElement> = BTreeMap::new();
    for event in events {
        if !is_set(&event.function) {
            continue;
        }
        let Some(element) = event.args.first() else {
            continue;
        };
        if event.error_code.as_deref().unwrap_or("0") != "0" {
            continue;
        }
        let value = event.args.get(1).cloned().unwrap_or_default();
        let entry = by_element
            .entry(element.as_str())
            .or_insert_with(|| CmiElement {
                element: element.clone(),
                value: String::new(),
                writes: Vec::new(),
            });
        entry.value = value.clone();
        entry.writes.push(CmiWrite {
            seq: event.seq,
            value,
        });
    }
    by_element.into_values().collect()
}

/// What to seed into the next launch when the last attempt suspended (SES-05).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResumeState {
    /// `cmi.core.entry` / `cmi.entry` for the next launch (always `"resume"` here).
    pub entry: String,
    /// `cmi.suspend_data` to restore from the suspended attempt.
    pub suspend_data: String,
}

/// The resume state for the *next* launch, derived from the most recent session:
/// `Some` only if that session suspended (`cmi.core.exit`/`cmi.exit` = `"suspend"`),
/// in which case the saved `suspend_data` is restored with `entry = "resume"`.
/// `None` means start a fresh attempt. Both spec spellings handled.
pub fn resume_state(events: &[SessionEvent]) -> Option<ResumeState> {
    // Scope to the current attempt: a reset discards any prior suspend, so the
    // next launch is `ab-initio` (None) unless this attempt itself suspended.
    let events = current_attempt(events);
    let last_session = events.iter().map(|e| e.session_id).max()?;
    let mut exit = String::new();
    let mut suspend_data = String::new();
    for event in events.iter().filter(|e| e.session_id == last_session) {
        if !is_set(&event.function) || event.error_code.as_deref().unwrap_or("0") != "0" {
            continue;
        }
        let Some(element) = event.args.first() else {
            continue;
        };
        let value = event.args.get(1).cloned().unwrap_or_default();
        match element.as_str() {
            "cmi.core.exit" | "cmi.exit" => exit = value,
            "cmi.suspend_data" => suspend_data = value,
            _ => {}
        }
    }
    (exit == "suspend").then_some(ResumeState {
        entry: "resume".to_string(),
        suspend_data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{ScormCall, SessionStore};

    fn set(element: &str, value: &str, error: &str) -> ScormCall {
        ScormCall {
            function: "LMSSetValue".to_string(),
            args: vec![element.to_string(), value.to_string()],
            return_value: Some(if error == "0" { "true" } else { "false" }.to_string()),
            error_code: Some(error.to_string()),
            timestamp_ms: 0,
        }
    }

    fn project_of(calls: Vec<ScormCall>) -> Vec<CmiElement> {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls);
        project(store.events())
    }

    #[test]
    fn projects_current_value_and_write_history_per_element() {
        let model = project_of(vec![
            set("cmi.core.score.raw", "85", "0"),
            set("cmi.core.lesson_status", "completed", "0"),
            set("cmi.core.score.raw", "90", "0"),
        ]);
        // Sorted by element path.
        assert_eq!(model.len(), 2);
        assert_eq!(model[0].element, "cmi.core.lesson_status");
        let score = &model[1];
        assert_eq!(score.element, "cmi.core.score.raw");
        assert_eq!(score.value, "90"); // current = last write
        assert_eq!(
            score
                .writes
                .iter()
                .map(|w| w.value.as_str())
                .collect::<Vec<_>>(),
            vec!["85", "90"]
        );
    }

    #[test]
    fn rejected_writes_are_not_data() {
        let model = project_of(vec![
            set("cmi.core.student_id", "x", "403"), // read-only → rejected
            set("cmi.core.score.raw", "abc", "405"), // bad type → rejected
            set("cmi.core.score.raw", "50", "0"),   // accepted
        ]);
        assert_eq!(model.len(), 1);
        assert_eq!(model[0].element, "cmi.core.score.raw");
        assert_eq!(model[0].value, "50");
    }

    #[test]
    fn an_empty_stream_projects_nothing() {
        assert!(project(&[]).is_empty());
    }

    fn events_of(calls: Vec<ScormCall>) -> Vec<SessionEvent> {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls);
        store.events().to_vec()
    }

    #[test]
    fn resume_state_is_set_when_the_attempt_suspended() {
        let resume = resume_state(&events_of(vec![
            set("cmi.suspend_data", "page-3", "0"),
            set("cmi.core.exit", "suspend", "0"),
        ]))
        .unwrap();
        assert_eq!(resume.entry, "resume");
        assert_eq!(resume.suspend_data, "page-3");
    }

    #[test]
    fn no_resume_state_for_a_normal_exit() {
        let events = events_of(vec![
            set("cmi.suspend_data", "x", "0"),
            set("cmi.core.exit", "logout", "0"),
        ]);
        assert!(resume_state(&events).is_none());
    }

    #[test]
    fn resume_state_handles_the_2004_exit_element() {
        let events = events_of(vec![
            set("cmi.suspend_data", "loc", "0"),
            set("cmi.exit", "suspend", "0"),
        ]);
        assert_eq!(resume_state(&events).unwrap().suspend_data, "loc");
    }

    #[test]
    fn a_reset_yields_an_empty_data_model() {
        // SES-05: reset → empty data model. The pre-reset writes stay in the log
        // but the projection scopes to the fresh attempt.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![set("cmi.core.lesson_status", "completed", "0")]);
        store.record_reset();
        assert!(project(store.events()).is_empty());
    }

    #[test]
    fn a_reset_clears_the_resume_state() {
        // SES-05: after a reset the next launch is ab-initio, not resume — even
        // though a prior attempt suspended.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            set("cmi.suspend_data", "page-3", "0"),
            set("cmi.core.exit", "suspend", "0"),
        ]);
        store.record_reset();
        assert!(resume_state(store.events()).is_none());
    }

    #[test]
    fn the_post_reset_attempt_can_still_suspend_and_resume() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![set("cmi.suspend_data", "old", "0")]);
        store.record_reset();
        store.record_scorm(vec![
            set("cmi.suspend_data", "new", "0"),
            set("cmi.exit", "suspend", "0"),
        ]);
        assert_eq!(resume_state(store.events()).unwrap().suspend_data, "new");
    }
}
