//! SCORM runtime (RTE) conformance over the captured session stream
//! (FR-S12-02 / FR-S20-02): flag API calls made in an invalid state — before
//! `Initialize`, after `Terminate`/`LMSFinish`, or a redundant second
//! `Initialize`. `scorm-again` answers each with the spec-correct error code; the
//! finding here is Conformica observing that the *content* called in a bad state,
//! detected from the call sequence (independent of the returned code). The session
//! store stays transport-agnostic; the SCORM-specific checks live here.

use std::collections::{BTreeMap, BTreeSet};

use crate::findings::{Finding, Severity};
use crate::session::{current_attempt, EventKind, SessionEvent};

const RTE: &str = "[SCORM12]/[SCORM2004] RTE";

/// A state-dependent API call made before `Initialize`.
pub const RULE_CALL_BEFORE_INIT: &str = "RT-CALL-BEFORE-INIT";
/// An API call made after `Terminate`/`LMSFinish`.
pub const RULE_CALL_AFTER_TERMINATE: &str = "RT-CALL-AFTER-TERMINATE";
/// `Initialize` called when the API was already initialized.
pub const RULE_ALREADY_INITIALIZED: &str = "RT-ALREADY-INITIALIZED";
/// A session was initialized but ended without `Terminate`/`LMSFinish`.
pub const RULE_NEVER_TERMINATED: &str = "RT-NEVER-TERMINATED";

#[derive(Clone, Copy)]
enum Role {
    Init,
    Terminate,
    StateDependent,
    /// `GetLastError`/`GetErrorString`/`GetDiagnostic` — valid in any state.
    AlwaysOk,
    Unknown,
}

fn role(function: &str) -> Role {
    match function {
        "LMSInitialize" | "Initialize" => Role::Init,
        "LMSFinish" | "Terminate" => Role::Terminate,
        "LMSGetValue" | "LMSSetValue" | "LMSCommit" | "GetValue" | "SetValue" | "Commit" => {
            Role::StateDependent
        }
        "LMSGetLastError" | "LMSGetErrorString" | "LMSGetDiagnostic" | "GetLastError"
        | "GetErrorString" | "GetDiagnostic" => Role::AlwaysOk,
        _ => Role::Unknown,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    NotInitialized,
    Initialized,
    Terminated,
}

/// Conformance findings for invalid-state calls across the session stream — one
/// state machine per session, emitted in stable order (FR-VAL-07).
pub fn check_session(events: &[SessionEvent]) -> Vec<Finding> {
    // Scope to the current attempt: a reset starts fresh, so the active findings
    // reflect this attempt only — the prior attempt stays in the log for audit
    // and its un-terminated session isn't a content fault the user preempted.
    let events = current_attempt(events);
    let mut by_session: BTreeMap<u64, Vec<&SessionEvent>> = BTreeMap::new();
    let mut force_killed: BTreeSet<u64> = BTreeSet::new();
    for event in events {
        by_session.entry(event.session_id).or_default().push(event);
        if event.kind == EventKind::ForceKill {
            force_killed.insert(event.session_id);
        }
    }
    let last = by_session.keys().next_back().copied();
    let mut findings = Vec::new();
    for (session_id, session_events) in &by_session {
        let is_last = Some(*session_id) == last;
        check_one(
            session_events,
            is_last,
            force_killed.contains(session_id),
            &mut findings,
        );
    }
    findings
}

fn check_one(
    events: &[&SessionEvent],
    is_last: bool,
    force_killed: bool,
    findings: &mut Vec<Finding>,
) {
    let mut state = State::NotInitialized;
    for event in events {
        match role(&event.function) {
            Role::Init => match state {
                // We treat any Initialize as a transition; scorm-again's first
                // Initialize always returns "true" and Phase 1 has no replay path,
                // so a failed Initialize isn't reachable here (revisit if it is).
                State::NotInitialized => state = State::Initialized,
                State::Initialized => findings.push(rt(
                    RULE_ALREADY_INITIALIZED,
                    event,
                    "when already initialized",
                )),
                State::Terminated => {
                    findings.push(rt(RULE_CALL_AFTER_TERMINATE, event, "after termination"))
                }
            },
            Role::Terminate => match state {
                State::Initialized => state = State::Terminated,
                State::NotInitialized => {
                    findings.push(rt(RULE_CALL_BEFORE_INIT, event, "before initialization"))
                }
                State::Terminated => {
                    findings.push(rt(RULE_CALL_AFTER_TERMINATE, event, "after termination"))
                }
            },
            Role::StateDependent => match state {
                State::Initialized => {}
                State::NotInitialized => {
                    findings.push(rt(RULE_CALL_BEFORE_INIT, event, "before initialization"))
                }
                State::Terminated => {
                    findings.push(rt(RULE_CALL_AFTER_TERMINATE, event, "after termination"))
                }
            },
            Role::AlwaysOk | Role::Unknown => {}
        }
    }
    // Content must terminate. A session that is over — superseded by a later
    // session, or force-killed (LCH-04) — yet was initialized and never called
    // Terminate/LMSFinish ended abnormally. A still-current, un-killed session
    // may simply still be running, so skip it.
    if (!is_last || force_killed) && state == State::Initialized {
        findings.push(session_finding(
            RULE_NEVER_TERMINATED,
            "the session was initialized but never terminated (no Terminate/LMSFinish)".to_string(),
        ));
    }
}

fn session_finding(rule: &str, message: String) -> Finding {
    Finding::new(rule, Severity::Error, message).with_citation(RTE)
}

fn rt(rule: &str, event: &SessionEvent, when: &str) -> Finding {
    Finding::new(
        rule,
        Severity::Error,
        format!("'{}' (seq {}) was called {when}", event.function, event.seq),
    )
    .with_citation(RTE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionStore;

    /// Build a one-session stream from a list of function names, via the real store.
    fn session(funcs: &[&str]) -> Vec<SessionEvent> {
        use crate::session::ScormCall;
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(
            funcs
                .iter()
                .map(|f| ScormCall {
                    function: f.to_string(),
                    args: Vec::new(),
                    return_value: None,
                    error_code: None,
                    timestamp_ms: 0,
                })
                .collect(),
        );
        store.events().to_vec()
    }

    #[test]
    fn a_valid_12_session_has_no_findings() {
        let events = session(&[
            "LMSInitialize",
            "LMSSetValue",
            "LMSGetValue",
            "LMSCommit",
            "LMSFinish",
        ]);
        assert!(check_session(&events).is_empty());
    }

    #[test]
    fn a_valid_2004_session_has_no_findings() {
        let events = session(&["Initialize", "SetValue", "GetValue", "Commit", "Terminate"]);
        assert!(check_session(&events).is_empty());
    }

    #[test]
    fn get_before_initialize_is_flagged() {
        let events = session(&["LMSGetValue", "LMSInitialize", "LMSFinish"]);
        let findings = check_session(&events);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_BEFORE_INIT);
        assert!(findings[0].message.contains("LMSGetValue"));
    }

    #[test]
    fn invalid_state_fixture_sequence_yields_one_before_init_finding() {
        // The exact sequence the fixtures/selftest/invalid-state SCO drives: a
        // read before Initialize (the SCO also calls LMSGetLastError to check the
        // 301), then a well-formed Initialize/Finish. Exactly one finding, so the
        // fixture's promised single RT-CALL-BEFORE-INIT is verified, not assumed.
        let events = session(&[
            "LMSGetValue",
            "LMSGetLastError",
            "LMSInitialize",
            "LMSFinish",
        ]);
        let findings = check_session(&events);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].rule_id, RULE_CALL_BEFORE_INIT);
        assert!(findings[0].message.contains("LMSGetValue"));
    }

    #[test]
    fn terminate_before_initialize_is_flagged() {
        let events = session(&["Terminate"]);
        let findings = check_session(&events);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_BEFORE_INIT);
    }

    #[test]
    fn call_after_terminate_is_flagged() {
        let events = session(&["LMSInitialize", "LMSFinish", "LMSSetValue"]);
        let findings = check_session(&events);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_AFTER_TERMINATE);
    }

    #[test]
    fn redundant_initialize_is_flagged() {
        let events = session(&["LMSInitialize", "LMSInitialize", "LMSFinish"]);
        let findings = check_session(&events);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_ALREADY_INITIALIZED);
    }

    #[test]
    fn initialize_after_terminate_is_after_termination_not_already_init() {
        let events = session(&["LMSInitialize", "LMSFinish", "LMSInitialize"]);
        let findings = check_session(&events);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_AFTER_TERMINATE);
    }

    #[test]
    fn get_last_error_before_init_is_allowed() {
        let events = session(&["LMSGetLastError", "LMSInitialize", "LMSFinish"]);
        assert!(check_session(&events).is_empty());
    }

    #[test]
    fn each_session_runs_its_own_state_machine() {
        // Session 1 valid; session 2 calls GetValue before its own Initialize.
        let mut store = SessionStore::default();
        use crate::session::ScormCall;
        let call = |f: &str| ScormCall {
            function: f.to_string(),
            args: Vec::new(),
            return_value: None,
            error_code: None,
            timestamp_ms: 0,
        };
        store.start_session();
        store.record_scorm(vec![call("LMSInitialize"), call("LMSFinish")]);
        store.start_session();
        store.record_scorm(vec![call("LMSGetValue")]);
        let findings = check_session(store.events());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_BEFORE_INIT);
    }

    fn calls(funcs: &[&str]) -> Vec<crate::session::ScormCall> {
        funcs
            .iter()
            .map(|f| crate::session::ScormCall {
                function: f.to_string(),
                args: Vec::new(),
                return_value: None,
                error_code: None,
                timestamp_ms: 0,
            })
            .collect()
    }

    #[test]
    fn a_superseded_session_that_never_terminated_is_flagged() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSSetValue"])); // no Finish
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSFinish"]));
        let findings = check_session(store.events());
        assert_eq!(
            findings
                .iter()
                .filter(|f| f.rule_id == RULE_NEVER_TERMINATED)
                .count(),
            1
        );
    }

    #[test]
    fn the_current_session_is_not_flagged_never_terminated() {
        // A single, still-current session that hasn't terminated yet is fine.
        let events = session(&["LMSInitialize", "LMSSetValue"]);
        assert!(check_session(&events)
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_superseded_never_initialized_session_is_not_never_terminated() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSGetLastError"])); // never initialized
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSFinish"]));
        assert!(check_session(store.events())
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_force_killed_session_that_never_terminated_is_flagged_immediately() {
        // LCH-04: force-kill an initialized-but-not-terminated session → finding,
        // even though it is the last (and only) session — no later session needed.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSSetValue"])); // no Finish
        store.record_force_kill();
        assert_eq!(
            check_session(store.events())
                .iter()
                .filter(|f| f.rule_id == RULE_NEVER_TERMINATED)
                .count(),
            1
        );
    }

    #[test]
    fn a_force_kill_after_a_clean_finish_is_not_flagged() {
        // The content terminated correctly; the user then killed the idle page.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSFinish"]));
        store.record_force_kill();
        assert!(check_session(store.events())
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_force_kill_before_initialize_is_not_never_terminated() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSGetLastError"])); // never initialized
        store.record_force_kill();
        assert!(check_session(store.events())
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_reset_discards_the_prior_attempts_findings() {
        // Attempt 1 misbehaves (Get before init); reset; attempt 2 is clean.
        // Findings scope to the current attempt, so attempt 1's finding is gone.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSGetValue", "LMSInitialize", "LMSFinish"]));
        store.record_reset();
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSFinish"]));
        assert!(check_session(store.events()).is_empty());
    }
}
