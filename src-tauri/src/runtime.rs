//! SCORM runtime (RTE) conformance over the captured session stream
//! (FR-S12-02 / FR-S20-02): flag API calls made in an invalid state — before
//! `Initialize`, after `Terminate`/`LMSFinish`, or a redundant second
//! `Initialize`. `scorm-again` answers each with the spec-correct error code; the
//! finding here is Conformica observing that the *content* called in a bad state,
//! detected from the call sequence (independent of the returned code). The session
//! store stays transport-agnostic; the SCORM-specific checks live here.

use std::collections::{BTreeMap, BTreeSet};

use crate::findings::{Finding, Severity};
use crate::session::{EventKind, SessionEvent, CLOSED_LATE};

const RTE: &str = "[SCORM12]/[SCORM2004] RTE";

/// A state-dependent API call made before `Initialize`.
pub const RULE_CALL_BEFORE_INIT: &str = "RT-CALL-BEFORE-INIT";
/// An API call made after `Terminate`/`LMSFinish`.
pub const RULE_CALL_AFTER_TERMINATE: &str = "RT-CALL-AFTER-TERMINATE";
/// `Initialize` called when the API was already initialized.
pub const RULE_ALREADY_INITIALIZED: &str = "RT-ALREADY-INITIALIZED";
/// A session was initialized but ended without `Terminate`/`LMSFinish`.
pub const RULE_NEVER_TERMINATED: &str = "RT-NEVER-TERMINATED";
/// A launched lesson never called `Initialize` successfully, so nothing about its runtime
/// behaviour was tested. Drives the Not tested verdict.
pub const RULE_NO_SESSION: &str = "RT-NO-SESSION";
/// Conformica truncated capture (a call storm or oversized values hit the
/// per-session budget); the verdict reflects only the captured prefix (APP-04). Also a
/// lesson that didn't close in time and wasn't seen to terminate.
pub const RULE_CAPTURE_TRUNCATED: &str = "RT-CAPTURE-TRUNCATED";
/// Content attempted to set a status element to an out-of-vocabulary value (the
/// LMS rejected it). Flagged from the rejected attempt (S12-04/S20-04).
pub const RULE_STATUS_VOCAB: &str = "RT-STATUS-VOCAB";
/// The session ended with `success_status="passed"` but `completion_status` not
/// `"completed"` — informational (the 2004 spec treats the two as orthogonal, so
/// this is an observation to review, not a violation) (S20-04).
pub const RULE_COMPLETION_SUCCESS: &str = "RT-COMPLETION-SUCCESS";
/// Content reused an objective id across indices in one session (S12-04/S20-04).
pub const RULE_OBJECTIVE_ID_UNIQUE: &str = "RT-OBJECTIVE-ID-UNIQUE";
/// Content wrote `suspend_data` longer than the spec's SPM (4096 / 64000) — an
/// interoperability risk: a conformant-minimum LMS may truncate it (S12-04/S20-04).
pub const RULE_SUSPEND_DATA_SPM: &str = "RT-SUSPEND-DATA-SPM";
/// Content's final `exit`/`cmi.core.exit` is `"suspend"` but its final
/// `suspend_data` is empty/unset — there is nothing to restore on resume (S12-04
/// exit/entry consistency). A logical inconsistency the LMS accepts.
pub const RULE_EXIT_CONSISTENCY: &str = "RT-EXIT-CONSISTENCY";
/// Content wrote an invalid `cmi.interactions.*` VALUE the LMS rejected — a
/// `learner_response`/`student_response` not matching the interaction `type`, an
/// out-of-vocabulary `result`, or a write before `type` was set (S20-04). A rejection
/// because the element is *unwritable* (a read-only `_count`/`_children` keyword) is NOT
/// this rule — that is the informational [`RULE_READONLY_WRITE`].
pub const RULE_INTERACTION_RESPONSE: &str = "RT-INTERACTION-RESPONSE";
/// Content attempted to SET a read-only / keyword data-model element (the LMS rejected
/// it: 1.2 → 402 keyword / 403 read-only; 2004 → 404). The element is LMS-maintained
/// and unwritable, so the attempt is harmless — the LMS refused it and no state changed.
/// **Informational** (never moves the verdict): a conformant SCO doesn't write these,
/// but a correctly-rejected write is a content quirk, not a conformance failure — and
/// it is a STRUCTURAL refusal, not the bad-VALUE rejection the vocab rules flag.
pub const RULE_READONLY_WRITE: &str = "RT-READONLY-WRITE";
/// Content set `adl.nav.request` to a value the LMS rejected — not a legal
/// navigation request (S20-04 / S20-06).
pub const RULE_NAV_REQUEST: &str = "RT-NAV-REQUEST";
/// Content wrote tracking data (score/status) while the launch `mode` was
/// `browse`/`review` or `credit` was `no-credit` — such a session should not be
/// recorded (S20-04 credit/mode consistency).
pub const RULE_CREDIT_MODE: &str = "RT-CREDIT-MODE";
/// Informational (SCORM 1.2): the reported `lesson_status` looks inconsistent with
/// `cmi.core.score.raw` versus the manifest `masteryscore` (S12-04 mastery-score
/// analysis). Advisory only — makes no conformance claim, never moves the verdict.
pub const RULE_MASTERY_SCORE: &str = "RT-MASTERY-SCORE";

#[derive(Clone, Copy, PartialEq)]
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

/// Conformance findings for invalid-state calls across ONE attempt's session
/// stream — one state machine per session, emitted in stable order (FR-VAL-07).
///
/// `events` is the attempt slice the CALLER chose (the live path passes
/// `current_attempt`; per-session/subset evaluation passes a single attempt). The
/// engine no longer re-scopes, so an arbitrary scope can be evaluated honestly
/// without re-deriving any rule (SES-04). A session that is not the last in its
/// attempt — superseded by a later launch — or whose lesson was closed (Terminate,
/// Reset) or force-killed, yet initialized and never terminated, ended abnormally; the
/// last (live) session may still be running, so it isn't faulted.
///
/// `capture_truncated` is the PACKAGE-wide capture-budget failure, derived from the
/// FULL log by the caller: once capture is truncated no scope can be certified, so
/// the Indeterminate-driving finding is emitted even if this slice looks clean
/// (Prime Directive 1).
pub fn check_session(events: &[SessionEvent], capture_truncated: bool) -> Vec<Finding> {
    let mut by_session: BTreeMap<u64, Vec<&SessionEvent>> = BTreeMap::new();
    let mut ended: BTreeSet<u64> = BTreeSet::new();
    for event in events {
        by_session.entry(event.session_id).or_default().push(event);
        if matches!(event.kind, EventKind::ForceKill | EventKind::Closed) {
            ended.insert(event.session_id);
        }
    }
    let last = by_session.keys().next_back().copied();
    let mut findings = Vec::new();
    for (session_id, session_events) in &by_session {
        let is_last = Some(*session_id) == last;
        check_one(
            session_events,
            !is_last || ended.contains(session_id),
            &mut findings,
        );
    }
    if capture_truncated {
        findings.push(capture_truncated_finding());
    }
    findings
}

/// The finding that drives the Indeterminate tier when capture was truncated
/// (rules::verdict_tier). Package-wide, so it is emitted for every scope of a
/// truncated package — the report says "couldn't fully verify" rather than a clean
/// pass over data we dropped (Prime Directive 1). One constructor so the text can
/// never drift between the live path and the per-session/subset paths.
pub fn capture_truncated_finding() -> Finding {
    Finding::new(
        RULE_CAPTURE_TRUNCATED,
        Severity::Warning,
        "capture was truncated (a call storm or oversized values exceeded Conformica's \
         capture budget); the session could not be fully observed, so it cannot be \
         certified conformant or non-conformant"
            .to_string(),
    )
    .with_citation(RTE)
}

fn check_one(events: &[&SessionEvent], over: bool, findings: &mut Vec<Finding>) {
    let mut state = State::NotInitialized;
    for event in events {
        match role(&event.function) {
            Role::Init => match state {
                // By name: a refused Initialize counts here too. RT-NO-SESSION catches a
                // session that never opened.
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
    // session, or its lesson closed or force-killed (LCH-04) — yet was opened and never
    // ended, ended abnormally. A still-current, open one may simply still be running, so
    // skip it. A call that the LMS refused, as it does LMSFinish("x"), opened or ended
    // nothing. The finding is pinned to the session's last captured event so it
    // attributes to that session (the per-session history, SES-04) and jump-links in the
    // conformance panel.
    let accepted = |r: Role| {
        events
            .iter()
            .any(|e| role(&e.function) == r && e.return_value.as_deref() != Some("false"))
    };
    if !over || !accepted(Role::Init) || accepted(Role::Terminate) {
        return;
    }
    // Where calls may be missing, the terminate can be one of them.
    let finding = if events.iter().any(|e| e.kind == EventKind::CaptureTruncated) {
        return; // the package-wide finding already says so
    } else if events.iter().any(|e| e.function == CLOSED_LATE) {
        Finding::new(
            RULE_CAPTURE_TRUNCATED,
            Severity::Warning,
            "the lesson did not close in time, so its last calls may be missing; it was not \
             seen to terminate, but it cannot be certified either way",
        )
        .with_citation(RTE)
    } else {
        session_finding(
            RULE_NEVER_TERMINATED,
            "the session was initialized but never terminated (no Terminate/LMSFinish)".to_string(),
        )
    };
    findings.push(match events.last() {
        Some(last) => finding.with_event(last.seq),
        None => finding,
    });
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
    .with_event(event.seq)
}

// ── Data-model & logical conformance rules (S12-04/S20-04) ───────────────────
// These run alongside the lifecycle state machine. Vocabulary/type rules fire on
// the content's REJECTED attempt (a spec-correct LMS refuses the bad value);
// logical rules fire on accepted-but-inconsistent values.

/// All runtime conformance findings for one attempt slice (chosen by the caller —
/// `current_attempt` for the live verdict, a single past attempt for per-session
/// history): the lifecycle state machine plus the data-model/logical rules.
/// `version` (`"12"`/`"2004"`) selects the suspend_data SPM; `mastery_score` is the
/// manifest's `<adlcp:masteryscore>` (1.2) for the informational mastery-score
/// analysis, `None` if absent. `capture_truncated` is the package-wide budget
/// failure (FULL log). Findings are grouped by check, each check deterministic.
pub fn check(
    events: &[SessionEvent],
    version: &str,
    mastery_score: Option<f64>,
    capture_truncated: bool,
) -> Vec<Finding> {
    let mut findings = check_session(events, capture_truncated);
    findings.extend(check_status_vocab(events));
    findings.extend(check_completion_success(events));
    findings.extend(check_objective_ids(events));
    findings.extend(check_suspend_data_spm(events, version));
    findings.extend(check_exit_consistency(events));
    findings.extend(check_interaction_responses(events, version));
    findings.extend(check_readonly_writes(events, version));
    findings.extend(check_nav_requests(events));
    findings.extend(check_credit_mode(events));
    findings.extend(check_mastery_score(events, version, mastery_score));
    if !capture_truncated {
        findings.extend(check_untested(events));
    }
    findings
}

/// One `RT-NO-SESSION` for each session in `events` whose lesson was launched but never
/// opened a SCORM session: no `Initialize` that the LMS accepted. Left out: an asset (it
/// isn't meant to make calls; `session::launched` doesn't count it either), and a lesson
/// that did open one in another session of `events`, since it has been tested. A
/// lesson that has only just started is in here until it calls Initialize, because nothing has
/// been tested yet.
pub fn check_untested(events: &[SessionEvent]) -> Vec<Finding> {
    untested(&by_session(events))
}

fn untested(sessions: &BTreeMap<u64, Vec<&SessionEvent>>) -> Vec<Finding> {
    let launch = |session: &[&SessionEvent]| {
        session
            .iter()
            .find(|e| e.kind == EventKind::SessionStart)
            .map(|e| (e.seq, e.args.get(2).cloned(), e.args.get(3).cloned()))
    };
    let opened = |session: &[&SessionEvent]| {
        session.iter().any(|e| {
            e.kind == EventKind::ScormCall
                && matches!(role(&e.function), Role::Init)
                && e.error_code.as_deref().unwrap_or("0") == "0"
        })
    };
    let tested: BTreeSet<String> = sessions
        .values()
        .filter(|s| opened(s))
        .filter_map(|s| launch(s)?.1)
        .collect();
    let mut findings = Vec::new();
    for (id, session) in sessions {
        let Some((seq, item, kind)) = launch(session) else {
            continue;
        };
        if opened(session)
            || kind.as_deref() == Some("asset")
            || item.as_ref().is_some_and(|i| tested.contains(i))
        {
            continue;
        }
        let item = item.map(|i| format!(" of item '{i}'")).unwrap_or_default();
        findings.push(cf(
            RULE_NO_SESSION,
            Severity::Warning,
            seq,
            format!(
                "session {id}{item} had no successful Initialize/LMSInitialize call, so its \
                 runtime behaviour was not tested. A SCO must find the LMS API and call it."
            ),
        ));
    }
    findings
}

fn is_set(function: &str) -> bool {
    function == "LMSSetValue" || function == "SetValue"
}

/// A conformance finding (non-lifecycle) at a given severity, citing the RTE and
/// linked to the `seq` of the call that triggered it (for the UI-04 jump-link).
fn cf(rule: &str, severity: Severity, seq: u64, message: String) -> Finding {
    Finding::new(rule, severity, message)
        .with_citation(RTE)
        .with_event(seq)
}

/// Group the given attempt slice's events by session, preserving order. The slice
/// is already scoped by the caller — the engine does not re-scope (SES-04).
fn by_session(events: &[SessionEvent]) -> BTreeMap<u64, Vec<&SessionEvent>> {
    let mut map: BTreeMap<u64, Vec<&SessionEvent>> = BTreeMap::new();
    for e in events {
        map.entry(e.session_id).or_default().push(e);
    }
    map
}

/// Split the full event log into attempts at `Reset` boundaries (the marker itself
/// belongs to neither side — it closes the prior attempt and opens the next). Each
/// returned slice is one attempt, in order; the last is the current attempt. The
/// engine's per-attempt `is_last`/never-terminated semantics are thus preserved
/// across the whole log when evaluating per session (SES-04).
fn attempts(events: &[SessionEvent]) -> Vec<&[SessionEvent]> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, e) in events.iter().enumerate() {
        if e.kind == EventKind::Reset {
            out.push(&events[start..i]);
            start = i + 1;
        }
    }
    out.push(&events[start..]);
    out
}

/// Per-session runtime conformance findings across the WHOLE log, attributed to the
/// session that triggered them (SES-04 history + honest subset export). Each attempt
/// is evaluated with the SAME engine the live verdict uses — no rule is re-derived —
/// and every finding (each now carries an event seq) is mapped back to its session.
/// Every session present in the log gets an entry, even one with no findings (so a
/// clean run shows up as Conformant). Package-wide capture truncation is NOT folded
/// in here — it applies to every session, so the caller adds it where the verdict is
/// computed (keeping a single truncation finding per scope, not one per session in a
/// flattened subset).
pub fn per_session(
    events: &[SessionEvent],
    version: &str,
    mastery_score: Option<f64>,
) -> BTreeMap<u64, Vec<Finding>> {
    let seq_to_session: BTreeMap<u64, u64> = events.iter().map(|e| (e.seq, e.session_id)).collect();
    let mut by_session: BTreeMap<u64, Vec<Finding>> = BTreeMap::new();
    for e in events {
        by_session.entry(e.session_id).or_default();
    }
    for attempt in attempts(events) {
        let attempt_sessions: BTreeSet<u64> = attempt.iter().map(|e| e.session_id).collect();
        // `false`: truncation is package-wide, added once by the caller per scope.
        for finding in check(attempt, version, mastery_score, false) {
            // Every finding check() emits carries the seq of the event that
            // triggered it (lifecycle findings included), so it attributes to the
            // session that owns that event — always within this attempt.
            match finding.event_seq.and_then(|s| seq_to_session.get(&s)) {
                Some(session) => by_session.entry(*session).or_default().push(finding),
                None => {
                    // A finding with no triggering event is attempt-level. check()'s
                    // findings all carry a seq today (capture truncation — the lone
                    // exception — is package-wide and added by callers), so this is a
                    // safety net: surface such a finding in EVERY session of the
                    // attempt rather than silently dropping it, which would let a
                    // future seq-less rule vanish from the history (Prime Directive 1).
                    debug_assert!(
                        false,
                        "per_session: finding without an event seq: {}",
                        finding.rule_id
                    );
                    for sid in &attempt_sessions {
                        by_session.entry(*sid).or_default().push(finding.clone());
                    }
                }
            }
        }
    }
    // An attempt doesn't fault a lesson that was tested in another session, but the
    // session without calls still has to say that it tested nothing.
    let truncated = events.iter().any(|e| e.kind == EventKind::CaptureTruncated);
    for (id, session) in self::by_session(events) {
        let findings = by_session.entry(id).or_default();
        findings.retain(|f| f.rule_id != RULE_NO_SESSION);
        if !truncated {
            findings.extend(untested(&BTreeMap::from([(id, session)])));
        }
    }
    by_session
}

/// The `ScormCall` events that occurred while their session was Initialized (after
/// `Initialize`, before `Terminate`). The vocabulary/type/legality rules consider
/// only these: a write rejected OUTSIDE the initialized window failed for a
/// lifecycle-state reason (owned by [`check_session`]) — its value was never the
/// problem, so reporting it as an "invalid value" would lie (Prime Directive 1)
/// and duplicate the lifecycle finding. Returned in seq order for determinism.
fn calls_while_initialized(events: &[SessionEvent]) -> Vec<&SessionEvent> {
    let mut out = Vec::new();
    for session_events in by_session(events).into_values() {
        let mut state = State::NotInitialized;
        for e in session_events {
            match role(&e.function) {
                Role::Init => {
                    if state == State::NotInitialized {
                        state = State::Initialized;
                    }
                }
                Role::Terminate => {
                    if state == State::Initialized {
                        state = State::Terminated;
                    }
                }
                _ => {
                    if state == State::Initialized && e.kind == EventKind::ScormCall {
                        out.push(e);
                    }
                }
            }
        }
    }
    out
}

/// RT-STATUS-VOCAB: a write to a status element rejected *while initialized* is
/// content attempting an out-of-vocabulary value (the LMS refused the value). A
/// rejection outside the initialized window is a lifecycle-state error, not a bad
/// value — [`calls_while_initialized`] excludes it so the lifecycle rule owns it.
fn check_status_vocab(events: &[SessionEvent]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for e in calls_while_initialized(events) {
        if !is_set(&e.function) {
            continue;
        }
        let Some(element) = e.args.first() else {
            continue;
        };
        let is_status = matches!(
            element.as_str(),
            "cmi.core.lesson_status" | "cmi.completion_status" | "cmi.success_status"
        );
        if is_status && e.error_code.as_deref().unwrap_or("0") != "0" {
            let value = e.args.get(1).map(String::as_str).unwrap_or("");
            findings.push(cf(
                RULE_STATUS_VOCAB,
                Severity::Error,
                e.seq,
                format!(
                    "content set {element} to the invalid value '{value}' (seq {}); the LMS rejected it with error {}",
                    e.seq,
                    e.error_code.as_deref().unwrap_or("?"),
                ),
            ));
        }
    }
    findings
}

/// RT-COMPLETION-SUCCESS: the session's *final* `success_status="passed"` while
/// its *final* `completion_status` isn't `"completed"`. Informational (the spec
/// treats the two as orthogonal — passing an assessment without completing the
/// content is legal), so this never moves the verdict. Evaluated on the final
/// values, not streaming, so a legal write order (`success` before `completion`)
/// is not falsely flagged.
fn check_completion_success(events: &[SessionEvent]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for events in by_session(events).values() {
        let mut completion: Option<String> = None;
        let mut success: Option<(String, u64)> = None;
        for e in events {
            if e.kind != EventKind::ScormCall
                || !is_set(&e.function)
                || e.error_code.as_deref().unwrap_or("0") != "0"
            {
                continue;
            }
            let Some(element) = e.args.first() else {
                continue;
            };
            let value = e.args.get(1).map(String::as_str).unwrap_or("");
            match element.as_str() {
                // Last accepted write wins — we judge the session's final state.
                "cmi.completion_status" => completion = Some(value.to_string()),
                "cmi.success_status" => success = Some((value.to_string(), e.seq)),
                _ => {}
            }
        }
        if let Some((success, seq)) = success {
            if success == "passed" && completion.as_deref() != Some("completed") {
                findings.push(cf(
                    RULE_COMPLETION_SUCCESS,
                    Severity::Info,
                    seq,
                    format!(
                        "cmi.success_status is 'passed' (seq {seq}) while cmi.completion_status is '{}', not 'completed'",
                        completion.as_deref().unwrap_or("unset"),
                    ),
                ));
            }
        }
    }
    findings
}

/// RT-OBJECTIVE-ID-UNIQUE: the same objective id written at two indices in one
/// session — a likely authoring error (the LMS permits it).
fn check_objective_ids(events: &[SessionEvent]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for events in by_session(events).values() {
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new(); // id value -> first index
        for e in events {
            if e.kind != EventKind::ScormCall
                || !is_set(&e.function)
                || e.error_code.as_deref().unwrap_or("0") != "0"
            {
                continue;
            }
            let Some(index) = e.args.first().and_then(|el| objective_id_index(el)) else {
                continue;
            };
            let Some(value) = e.args.get(1) else {
                continue;
            };
            match seen.get(value.as_str()) {
                Some(&first) if first != index => findings.push(cf(
                    RULE_OBJECTIVE_ID_UNIQUE,
                    Severity::Warning,
                    e.seq,
                    format!(
                        "objective id '{value}' is reused at cmi.objectives.{first}.id and cmi.objectives.{index}.id (seq {})",
                        e.seq,
                    ),
                )),
                None => {
                    seen.insert(value.as_str(), index);
                }
                _ => {}
            }
        }
    }
    findings
}

/// The array index of a `cmi.objectives.<n>.id` element, or `None`.
fn objective_id_index(element: &str) -> Option<&str> {
    element
        .strip_prefix("cmi.objectives.")
        .and_then(|rest| rest.strip_suffix(".id"))
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// RT-SUSPEND-DATA-SPM: suspend_data longer than the version's SPM — an interop
/// risk (a conformant-minimum LMS may truncate it).
fn check_suspend_data_spm(events: &[SessionEvent], version: &str) -> Vec<Finding> {
    let spm = if version == "2004" { 64_000 } else { 4_096 };
    let mut findings = Vec::new();
    for e in events {
        if e.kind != EventKind::ScormCall || !is_set(&e.function) {
            continue;
        }
        if e.args.first().map(String::as_str) != Some("cmi.suspend_data") {
            continue;
        }
        let len = e.args.get(1).map(|v| v.chars().count()).unwrap_or(0);
        if len > spm {
            findings.push(cf(
                RULE_SUSPEND_DATA_SPM,
                Severity::Warning,
                e.seq,
                format!(
                    "cmi.suspend_data is {len} characters (seq {}), exceeding the SCORM {version} SPM of {spm}; a conformant-minimum LMS may truncate it",
                    e.seq,
                ),
            ));
        }
    }
    findings
}

/// RT-EXIT-CONSISTENCY: per session, content's final accepted `exit` value is
/// `"suspend"` but its final `suspend_data` is empty/unset — on resume there is
/// nothing to restore. A logical inconsistency the LMS accepts. Judged on final
/// values (last write wins), so an empty `suspend_data` write, or one later
/// cleared, is caught just like never writing it.
fn check_exit_consistency(events: &[SessionEvent]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (_, events) in by_session(events) {
        let mut last_exit: Option<String> = None;
        let mut suspend_data: Option<String> = None;
        let mut exit_seq = 0;
        for e in &events {
            if e.kind != EventKind::ScormCall
                || !is_set(&e.function)
                || e.error_code.as_deref().unwrap_or("0") != "0"
            {
                continue;
            }
            let Some(element) = e.args.first() else {
                continue;
            };
            match element.as_str() {
                "cmi.core.exit" | "cmi.exit" => {
                    last_exit = e.args.get(1).cloned();
                    exit_seq = e.seq;
                }
                "cmi.suspend_data" => {
                    suspend_data = Some(e.args.get(1).cloned().unwrap_or_default())
                }
                _ => {}
            }
        }
        let has_state = suspend_data.as_deref().is_some_and(|d| !d.is_empty());
        if last_exit.as_deref() == Some("suspend") && !has_state {
            findings.push(cf(
                RULE_EXIT_CONSISTENCY,
                Severity::Warning,
                exit_seq,
                format!(
                    "content set exit to 'suspend' (seq {exit_seq}) but its cmi.suspend_data is empty; there is nothing to restore on resume"
                ),
            ));
        }
    }
    findings
}

/// Whether the LMS refused this SET because the `element` is UNWRITABLE — a read-only
/// element or a `_count`/`_children` keyword — distinct from a VALUE rejection
/// (type/vocabulary/range/index). Read-only codes are authoritative and element-agnostic
/// (1.2 → 403, 2004 → 404). A 1.2 **402** only counts as unwritable when the element
/// actually IS a keyword: scorm-again < 3.3.2 also returned 402 for a non-sequential array
/// index (a writable element rejected for a bad index, e.g. `cmi.interactions.1.id` before
/// index 0 — a genuine content fault; ≥ 3.3.2 returns 201), so the keyword guard keeps such
/// a write a real interaction error under either code. (2004 returns 351, not 404, for a
/// gapped index, so 404 is unambiguous.) Codes pinned by the `fidelity.scorm12`/`scorm2004`
/// self-tests.
fn is_unwritable_element_error(element: &str, code: &str, version: &str) -> bool {
    match version {
        "2004" => code == "404",
        _ => code == "403" || (code == "402" && is_keyword_element(element)),
    }
}

/// A read-only array-count / children keyword (`*._count` / `*._children`) — never
/// settable in any version.
fn is_keyword_element(element: &str) -> bool {
    element.ends_with("._count") || element.ends_with("._children")
}

/// RT-READONLY-WRITE (informational): content SET a read-only / keyword element and the
/// LMS refused it (unwritable). Harmless — nothing changed — but a conformant SCO does
/// not write LMS-maintained elements. Never moves the verdict.
fn check_readonly_writes(events: &[SessionEvent], version: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for e in calls_while_initialized(events) {
        if !is_set(&e.function) {
            continue;
        }
        let Some(element) = e.args.first() else {
            continue;
        };
        let Some(code) = e.error_code.as_deref() else {
            continue;
        };
        if is_unwritable_element_error(element, code, version) {
            findings.push(cf(
                RULE_READONLY_WRITE,
                Severity::Info,
                e.seq,
                format!(
                    "content attempted to write the read-only element {element} (seq {}); \
                     the LMS correctly rejected it (error {code}). Read-only / keyword elements \
                     are LMS-maintained and cannot be set — a conformant SCO does not write them.",
                    e.seq,
                ),
            ));
        }
    }
    findings
}

/// RT-INTERACTION-RESPONSE: a rejected write to a `cmi.interactions.*` element because
/// content sent an invalid VALUE the LMS refused (type/response mismatch, out-of-vocab
/// result, or a write before `type` was set). A refusal because the element is
/// UNWRITABLE (a read-only `_count`/`_children` keyword) is NOT a bad-value/response
/// issue — that is the informational `RT-READONLY-WRITE`, so it is skipped here.
fn check_interaction_responses(events: &[SessionEvent], version: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for e in calls_while_initialized(events) {
        if !is_set(&e.function) {
            continue;
        }
        let Some(element) = e.args.first() else {
            continue;
        };
        if !element.starts_with("cmi.interactions.") {
            continue;
        }
        let code = e.error_code.as_deref().unwrap_or("0");
        if code != "0" && !is_unwritable_element_error(element, code, version) {
            let value = e.args.get(1).map(String::as_str).unwrap_or("");
            findings.push(cf(
                RULE_INTERACTION_RESPONSE,
                Severity::Error,
                e.seq,
                format!(
                    "content set {element} to the invalid value '{value}' (seq {}); the LMS rejected it with error {code}",
                    e.seq,
                ),
            ));
        }
    }
    findings
}

/// RT-NAV-REQUEST: a rejected write to `adl.nav.request` — content asked for a
/// navigation request the LMS refused as not legal.
fn check_nav_requests(events: &[SessionEvent]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for e in calls_while_initialized(events) {
        if !is_set(&e.function) {
            continue;
        }
        if e.args.first().map(String::as_str) != Some("adl.nav.request") {
            continue;
        }
        if e.error_code.as_deref().unwrap_or("0") != "0" {
            let value = e.args.get(1).map(String::as_str).unwrap_or("");
            findings.push(cf(
                RULE_NAV_REQUEST,
                Severity::Error,
                e.seq,
                format!(
                    "content set adl.nav.request to the invalid value '{value}' (seq {}); the LMS rejected it with error {}",
                    e.seq,
                    e.error_code.as_deref().unwrap_or("?"),
                ),
            ));
        }
    }
    findings
}

/// RT-CREDIT-MODE: per session, content wrote tracking data (score/status) while
/// the launch `mode` was `browse`/`review` or `credit` was `no-credit` — such a
/// session should not be recorded. `mode`/`credit` are read-only and LMS-set, so
/// we learn their values from the content's own reads of them.
///
/// Phase 1 always launches in `normal` mode with `credit`, so the precondition
/// never holds in practice (see `docs/decisions.md`); the rule is correct and
/// ready for when a launch-mode selector lands, and fires under test by seeding
/// the read. It produces no false negatives meanwhile — there is no browse/review
/// session to miss.
fn check_credit_mode(events: &[SessionEvent]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (_, events) in by_session(events) {
        // The mode/credit the content observed, from its most recent read of each.
        let mut mode = String::from("normal");
        let mut credit = String::from("credit");
        for e in &events {
            if e.kind != EventKind::ScormCall {
                continue;
            }
            if e.function.contains("GetValue") {
                if let (Some(element), Some(value)) = (e.args.first(), e.return_value.as_deref()) {
                    match element.as_str() {
                        "cmi.core.lesson_mode" | "cmi.mode" => mode = value.to_string(),
                        "cmi.core.credit" | "cmi.credit" => credit = value.to_string(),
                        _ => {}
                    }
                }
            }
        }
        let untracked = matches!(mode.as_str(), "browse" | "review") || credit == "no-credit";
        if !untracked {
            continue;
        }
        for e in &events {
            if e.kind != EventKind::ScormCall
                || !is_set(&e.function)
                || e.error_code.as_deref().unwrap_or("0") != "0"
            {
                continue;
            }
            if e.args.first().is_some_and(|el| is_tracking(el)) {
                let reason = if credit == "no-credit" {
                    "credit is 'no-credit'".to_string()
                } else {
                    format!("mode is '{mode}'")
                };
                findings.push(cf(
                    RULE_CREDIT_MODE,
                    Severity::Warning,
                    e.seq,
                    format!(
                        "content wrote tracking data {} (seq {}) while {reason}; this session should not be recorded",
                        e.args.first().map(String::as_str).unwrap_or(""),
                        e.seq,
                    ),
                ));
                break; // one finding per session is enough to flag the issue
            }
        }
    }
    findings
}

/// Whether an element is recordable tracking data (score or completion/success
/// status) — what a `browse`/`review`/`no-credit` session should not write.
fn is_tracking(element: &str) -> bool {
    element.starts_with("cmi.core.score.")
        || element.starts_with("cmi.score.")
        || matches!(
            element,
            "cmi.core.lesson_status" | "cmi.completion_status" | "cmi.success_status"
        )
}

/// RT-MASTERY-SCORE (informational, SCORM 1.2 only): surface a possible mismatch
/// between the content's reported `lesson_status` and its `cmi.core.score.raw`
/// against the manifest `masteryscore`. Strictly advisory — it states both values
/// and the assumption that `masteryscore` and `score.raw` share a scale (the 1.2
/// convention), makes no conformance claim, and is `Info` so it never moves the
/// verdict. We only flag the unambiguous direction (a pass below mastery or a fail
/// at/above it); ambiguous statuses are left alone.
fn check_mastery_score(
    events: &[SessionEvent],
    version: &str,
    mastery_score: Option<f64>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    if version != "12" {
        return findings;
    }
    let Some(mastery) = mastery_score else {
        return findings;
    };
    for (_, events) in by_session(events) {
        let mut raw: Option<f64> = None;
        let mut status: Option<(String, u64)> = None;
        for e in &events {
            if e.kind != EventKind::ScormCall
                || !is_set(&e.function)
                || e.error_code.as_deref().unwrap_or("0") != "0"
            {
                continue;
            }
            let Some(element) = e.args.first() else {
                continue;
            };
            let value = e.args.get(1).map(String::as_str).unwrap_or("");
            match element.as_str() {
                "cmi.core.score.raw" => raw = value.parse::<f64>().ok(),
                "cmi.core.lesson_status" => status = Some((value.to_string(), e.seq)),
                _ => {}
            }
        }
        let (Some(raw), Some((status, seq))) = (raw, status) else {
            continue;
        };
        let inconsistent = match status.as_str() {
            "passed" | "completed" => raw < mastery,
            "failed" => raw >= mastery,
            _ => false,
        };
        if inconsistent {
            findings.push(cf(
                RULE_MASTERY_SCORE,
                Severity::Info,
                seq,
                format!(
                    "content reported lesson_status='{status}' (seq {seq}) with cmi.core.score.raw={raw} against the manifest masteryscore of {mastery}; review whether the status is intended (assumes score.raw and masteryscore share a scale)"
                ),
            ));
        }
    }
    findings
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
        assert!(check_session(&events, false).is_empty());
    }

    #[test]
    fn a_valid_2004_session_has_no_findings() {
        let events = session(&["Initialize", "SetValue", "GetValue", "Commit", "Terminate"]);
        assert!(check_session(&events, false).is_empty());
    }

    #[test]
    fn get_before_initialize_is_flagged() {
        let events = session(&["LMSGetValue", "LMSInitialize", "LMSFinish"]);
        let findings = check_session(&events, false);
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
        let findings = check_session(&events, false);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].rule_id, RULE_CALL_BEFORE_INIT);
        assert!(findings[0].message.contains("LMSGetValue"));
    }

    #[test]
    fn terminate_before_initialize_is_flagged() {
        let events = session(&["Terminate"]);
        let findings = check_session(&events, false);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_BEFORE_INIT);
    }

    #[test]
    fn call_after_terminate_is_flagged() {
        let events = session(&["LMSInitialize", "LMSFinish", "LMSSetValue"]);
        let findings = check_session(&events, false);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_AFTER_TERMINATE);
    }

    #[test]
    fn redundant_initialize_is_flagged() {
        let events = session(&["LMSInitialize", "LMSInitialize", "LMSFinish"]);
        let findings = check_session(&events, false);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_ALREADY_INITIALIZED);
    }

    #[test]
    fn initialize_after_terminate_is_after_termination_not_already_init() {
        let events = session(&["LMSInitialize", "LMSFinish", "LMSInitialize"]);
        let findings = check_session(&events, false);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_CALL_AFTER_TERMINATE);
    }

    #[test]
    fn get_last_error_before_init_is_allowed() {
        let events = session(&["LMSGetLastError", "LMSInitialize", "LMSFinish"]);
        assert!(check_session(&events, false).is_empty());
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
        let findings = check_session(store.events(), false);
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
        let findings = check_session(store.events(), false);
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
        assert!(check_session(&events, false)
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
        assert!(check_session(store.events(), false)
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_closed_session_that_never_terminated_is_flagged_immediately() {
        let refused = |f: &str| crate::session::ScormCall {
            return_value: Some("false".to_string()),
            error_code: Some("201".to_string()),
            ..calls(&[f]).remove(0)
        };
        let init = || calls(&["LMSInitialize"]).remove(0);
        let init_2004 = || calls(&["Initialize"]).remove(0);
        // (calls, RT-NEVER-TERMINATED findings once the lesson is closed)
        let cases = [
            (vec![init()], 1),
            (vec![init_2004()], 1),
            (calls(&["LMSInitialize", "LMSSetValue", "LMSCommit"]), 1),
            (calls(&["LMSInitialize", "LMSFinish"]), 0),
            (calls(&["Initialize", "Terminate"]), 0),
            // It never opened a session, so there is none to end.
            (calls(&[]), 0),
            (calls(&["LMSGetLastError"]), 0),
            (vec![refused("LMSInitialize")], 0),
            // The LMS refused the sign-off, so the session is still open.
            (vec![init(), refused("LMSFinish")], 1),
            (vec![init_2004(), refused("Terminate")], 1),
            (
                vec![
                    init(),
                    refused("LMSFinish"),
                    calls(&["LMSFinish"]).remove(0),
                ],
                0,
            ),
        ];
        for (made, expected) in cases {
            let mut store = SessionStore::default();
            store.start_session();
            store.record_scorm(made.clone());
            let count = |store: &SessionStore| {
                let findings = check_session(store.events(), false);
                let never = |f: &&Finding| f.rule_id == RULE_NEVER_TERMINATED;
                findings.iter().filter(never).count()
            };
            assert_eq!(count(&store), 0, "still open: {made:?}");
            store.record_closed(false);
            assert_eq!(count(&store), expected, "{made:?}");
        }
    }

    #[test]
    fn a_lesson_closed_late_is_indeterminate_unless_it_terminated() {
        use crate::rules::{verdict_tier, VerdictTier};
        for (made, tier) in [
            (calls(&["LMSInitialize"]), VerdictTier::Indeterminate),
            (
                calls(&["LMSInitialize", "LMSFinish"]),
                VerdictTier::Conformant,
            ),
        ] {
            let mut store = SessionStore::default();
            store.start_session();
            store.record_scorm(made);
            store.record_closed(true);
            let findings = check(store.events(), "12", None, false);
            assert_eq!(verdict_tier(&findings, true), tier, "{findings:?}");
            assert_eq!(count(&findings, RULE_NEVER_TERMINATED), 0);
        }
    }

    #[test]
    fn a_dropped_call_is_not_a_missing_terminate() {
        // The budget ran out before the lesson terminated, so its LMSFinish was dropped.
        let mut store = SessionStore::default();
        store.start_session();
        let big = "y".repeat(70_000);
        let mut storm = calls(&["LMSInitialize"]);
        storm.extend((0..600).map(|_| set("cmi.suspend_data", &big, "0")));
        storm.extend(calls(&["LMSFinish"]));
        store.record_scorm(storm);
        store.record_closed(false);
        assert_eq!(
            store.events().last().unwrap().kind,
            EventKind::Closed,
            "the marker is kept"
        );
        let findings = check(store.events(), "12", None, true);
        assert_eq!(count(&findings, RULE_NEVER_TERMINATED), 0);
        assert_eq!(count(&findings, RULE_CAPTURE_TRUNCATED), 1);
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
            check_session(store.events(), false)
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
        assert!(check_session(store.events(), false)
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_force_kill_before_initialize_is_not_never_terminated() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSGetLastError"])); // never initialized
        store.record_force_kill();
        assert!(check_session(store.events(), false)
            .iter()
            .all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn a_reset_discards_the_prior_attempts_findings() {
        // Attempt 1 misbehaves (Get before init); reset; attempt 2 is clean. The
        // live verdict scopes to the current attempt — the caller passes it; the
        // engine no longer collapses attempts itself (SES-04) — so attempt 1's
        // finding is gone from the live scope (but `per_session` still surfaces it).
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls(&["LMSGetValue", "LMSInitialize", "LMSFinish"]));
        store.record_reset();
        store.start_session();
        store.record_scorm(calls(&["LMSInitialize", "LMSFinish"]));
        assert!(check_session(crate::session::current_attempt(store.events()), false).is_empty());
    }

    // ── SES-04: per-session evaluation across attempts ──────────────────────

    /// An accepted lifecycle/no-arg call (return "true", error 0).
    fn accepted(function: &str) -> crate::session::ScormCall {
        crate::session::ScormCall {
            function: function.to_string(),
            args: vec![String::new()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    #[test]
    fn per_session_attributes_findings_across_attempts() {
        // Attempt 1 (session 1) writes an out-of-vocab status the LMS rejects →
        // RT-STATUS-VOCAB. Reset. Attempt 2 (session 2) is clean.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            accepted("LMSInitialize"),
            set("cmi.core.lesson_status", "bogus", "405"),
            accepted("LMSFinish"),
        ]);
        store.record_reset();
        store.start_session();
        store.record_scorm(vec![accepted("LMSInitialize"), accepted("LMSFinish")]);

        let per = per_session(store.events(), "12", None);
        // The error attributes to session 1; session 2 is clean — and both appear.
        assert!(per[&1].iter().any(|f| f.rule_id == RULE_STATUS_VOCAB));
        assert!(per[&2].is_empty());
        // The LIVE verdict (current attempt) never sees session 1's error — the
        // history surfacing it is exactly the SES-04 capability, and it does not
        // change what the live panel shows (no regression).
        assert!(
            check_session(crate::session::current_attempt(store.events()), false)
                .iter()
                .all(|f| f.rule_id != RULE_STATUS_VOCAB)
        );
    }

    #[test]
    fn per_session_flags_superseded_and_closed_but_not_the_live_session() {
        // Attempt 1: session 1 (initialized, never terminated) is SUPERSEDED by a
        // relaunch (session 2, same attempt, also never terminated). The user then
        // RESETS. Attempt 2: session 3 (live) is still running.
        let mut store = SessionStore::default();
        store.start_session(); // 1
        store.record_scorm(vec![accepted("LMSInitialize")]);
        store.start_session(); // 2 — supersedes 1 within attempt 1
        store.record_scorm(vec![accepted("LMSInitialize")]);
        store.record_closed(false); // the reset closes the lesson first
        store.record_reset();
        store.start_session(); // 3 — live
        store.record_scorm(vec![accepted("LMSInitialize")]);

        let per = per_session(store.events(), "12", None);
        // 1 was superseded mid-attempt → never-terminated is a real content fault.
        assert!(per[&1].iter().any(|f| f.rule_id == RULE_NEVER_TERMINATED));
        // 2 was closed by the reset, and had its chance to terminate as it closed.
        assert!(per[&2].iter().any(|f| f.rule_id == RULE_NEVER_TERMINATED));
        // 3 is live (may still be running) → not flagged.
        assert!(per[&3].iter().all(|f| f.rule_id != RULE_NEVER_TERMINATED));
    }

    #[test]
    fn per_session_omits_the_package_wide_truncation_finding() {
        // per_session returns pure per-session conformance findings; the package-wide
        // truncation finding is added by callers (one per scope, not one per session).
        let val = "z".repeat(70_000);
        let mut store = SessionStore::default();
        store.start_session();
        let mut storm = vec![accepted("LMSInitialize")];
        storm.extend((0..600).map(|_| set("cmi.suspend_data", &val, "0")));
        store.record_scorm(storm);
        let per = per_session(store.events(), "12", None);
        assert!(per
            .values()
            .flatten()
            .all(|f| f.rule_id != RULE_CAPTURE_TRUNCATED));
    }

    #[test]
    fn per_session_includes_every_session_even_clean_ones() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![accepted("LMSInitialize"), accepted("LMSFinish")]);
        store.start_session();
        store.record_scorm(vec![accepted("LMSInitialize"), accepted("LMSFinish")]);
        let per = per_session(store.events(), "12", None);
        assert_eq!(per.len(), 2);
        assert!(per[&1].is_empty() && per[&2].is_empty());
    }

    // ── Data-model / logical rules (S12-04/S20-04) ──────────────────────────

    fn set(element: &str, value: &str, error: &str) -> crate::session::ScormCall {
        crate::session::ScormCall {
            function: "LMSSetValue".to_string(),
            args: vec![element.to_string(), value.to_string()],
            return_value: Some(if error == "0" { "true" } else { "false" }.to_string()),
            error_code: Some(error.to_string()),
            timestamp_ms: 0,
        }
    }

    /// An accepted `Initialize`, so `run`'s calls land in the initialized window
    /// the vocabulary/type rules require.
    fn init_call() -> crate::session::ScormCall {
        crate::session::ScormCall {
            function: "LMSInitialize".to_string(),
            args: vec![String::new()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    fn finish_call() -> crate::session::ScormCall {
        crate::session::ScormCall {
            function: "LMSFinish".to_string(),
            args: vec![String::new()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    // APP-04 / Prime Directive 1: a truncated session is Indeterminate, and — the
    // bug the adversarial review caught — a real violation in the dropped tail must
    // NOT let it read better than the same session un-truncated.
    #[test]
    fn truncated_capture_is_indeterminate_and_does_not_launder_a_tail_violation() {
        // A benign accepted storm exhausts the budget while initialized, then a real
        // violation (an out-of-vocab status write the LMS rejects) lands in the
        // dropped tail.
        let val = "z".repeat(70_000);
        let mut storm: Vec<_> = (0..600)
            .map(|_| set("cmi.suspend_data", &val, "0"))
            .collect();
        storm.push(set("cmi.core.lesson_status", "bogus", "405")); // would be RT-STATUS-VOCAB
        let findings = run(storm, "12");
        assert!(findings.iter().any(|f| f.rule_id == RULE_CAPTURE_TRUNCATED));
        // The verdict is Indeterminate — not Conformant/-with-warnings — and the
        // un-observable tail can't make it pass.
        assert_eq!(
            crate::rules::verdict_tier(&findings, true),
            crate::rules::VerdictTier::Indeterminate
        );
    }

    fn run(calls: Vec<crate::session::ScormCall>, version: &str) -> Vec<Finding> {
        let mut store = SessionStore::default();
        store.start_session();
        // Prepend Initialize: the data-model rules consider only calls made while
        // initialized, which is the realistic state for these writes.
        let mut seq = vec![init_call()];
        seq.extend(calls);
        store.record_scorm(seq);
        let truncated = store
            .events()
            .iter()
            .any(|e| e.kind == EventKind::CaptureTruncated);
        check(store.events(), version, None, truncated)
    }

    fn ten_k_session() -> Vec<SessionEvent> {
        let finish = crate::session::ScormCall {
            function: "LMSFinish".to_string(),
            args: vec![String::new()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        };
        let mut seq = vec![init_call()];
        seq.extend((0..10_000).map(|_| set("cmi.core.score.raw", "50", "0")));
        seq.push(finish);
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(seq);
        store.events().to_vec()
    }

    // NFR-04: a 10k-event session's data-layer projections (verdict, coverage, CMI
    // model) complete and stay bounded — "10k-event sessions navigable". Gating +
    // deterministic (no timing).
    #[test]
    fn ten_k_event_session_projections_are_bounded() {
        let events = ten_k_session();
        let findings = check(&events, "12", None, false);
        let coverage = crate::coverage::compute_coverage(&events, "12");
        let model = crate::cmi::project(&events, "12");
        // init -> 10k identical score writes -> finish: no per-event finding
        // explosion, with a populated coverage + model.
        assert!(
            findings.len() < 50,
            "finding count not bounded: {}",
            findings.len()
        );
        assert!(!coverage.groups_exercised.is_empty());
        assert!(!model.is_empty());
    }

    // NFR-04 perf number (release) — see docs/PERF.md. #[ignore]d out of the gating
    // suite; run via `npm run perf`.
    #[test]
    #[ignore = "perf: run via `npm run perf`"]
    fn perf_10k_event_projection() {
        let events = ten_k_session();
        let t = std::time::Instant::now();
        let _ = check(&events, "12", None, false);
        let _ = crate::coverage::compute_coverage(&events, "12");
        let _ = crate::cmi::project(&events, "12");
        let elapsed = t.elapsed();
        eprintln!(
            "PERF 10k_event_projection {:.3}s (budget: navigable)",
            elapsed.as_secs_f64()
        );
        assert!(
            elapsed.as_secs() < 30,
            "catastrophic 10k-event regression: {elapsed:?}"
        );
    }

    /// Like `run`, but with a manifest masteryscore for the mastery-score analysis.
    fn run_with_mastery(
        calls: Vec<crate::session::ScormCall>,
        version: &str,
        mastery: f64,
    ) -> Vec<Finding> {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls);
        let truncated = store
            .events()
            .iter()
            .any(|e| e.kind == EventKind::CaptureTruncated);
        check(store.events(), version, Some(mastery), truncated)
    }

    fn count(findings: &[Finding], rule: &str) -> usize {
        findings.iter().filter(|f| f.rule_id == rule).count()
    }

    #[test]
    fn status_vocab_flags_a_rejected_status_write_only() {
        // A rejected lesson_status write (the LMS refused the bad value) is flagged.
        assert_eq!(
            count(
                &run(vec![set("cmi.core.lesson_status", "bogus", "405")], "12"),
                RULE_STATUS_VOCAB
            ),
            1
        );
        // An accepted status write is not.
        assert_eq!(
            count(
                &run(vec![set("cmi.core.lesson_status", "completed", "0")], "12"),
                RULE_STATUS_VOCAB
            ),
            0
        );
    }

    #[test]
    fn rejected_attempt_rules_ignore_state_errors_only_the_lifecycle_rule_fires() {
        // A VALID value rejected with a STATE error code (the call was made before
        // Initialize / after Terminate) is a lifecycle fault, not a bad value. Only
        // the lifecycle rule may fire — the vocab/type/nav rules must stay silent,
        // or they would lie about the value and duplicate the finding (PD1).

        // Before init: valid status / interaction / nav writes, each rejected with a
        // state error code (1.2 301 / 2004 132). Build the streams directly so the
        // writes precede any Initialize.
        let status = {
            let mut s = SessionStore::default();
            s.start_session();
            s.record_scorm(vec![set("cmi.core.lesson_status", "completed", "301")]);
            check(s.events(), "12", None, false)
        };
        assert_eq!(count(&status, RULE_STATUS_VOCAB), 0, "{status:?}");
        assert_eq!(count(&status, RULE_CALL_BEFORE_INIT), 1);

        let nav = {
            let mut s = SessionStore::default();
            s.start_session();
            s.record_scorm(vec![set("adl.nav.request", "continue", "132")]);
            check(s.events(), "2004", None, false)
        };
        assert_eq!(count(&nav, RULE_NAV_REQUEST), 0, "{nav:?}");
        assert_eq!(count(&nav, RULE_CALL_BEFORE_INIT), 1);

        // After terminate: a valid interaction write rejected with a state error.
        let interaction = {
            let mut s = SessionStore::default();
            s.start_session();
            s.record_scorm(vec![
                init_call(),
                crate::session::ScormCall {
                    function: "LMSFinish".to_string(),
                    args: vec![String::new()],
                    return_value: Some("true".to_string()),
                    error_code: Some("0".to_string()),
                    timestamp_ms: 0,
                },
                set("cmi.interactions.0.learner_response", "true", "133"),
            ]);
            check(s.events(), "2004", None, false)
        };
        assert_eq!(
            count(&interaction, RULE_INTERACTION_RESPONSE),
            0,
            "{interaction:?}"
        );
        assert_eq!(count(&interaction, RULE_CALL_AFTER_TERMINATE), 1);
    }

    #[test]
    fn completion_success_flags_passed_without_completed() {
        // Passed with completion left unset → informational finding (Info).
        let findings = run(vec![set("cmi.success_status", "passed", "0")], "2004");
        assert_eq!(count(&findings, RULE_COMPLETION_SUCCESS), 1);
        assert!(findings
            .iter()
            .find(|f| f.rule_id == RULE_COMPLETION_SUCCESS)
            .is_some_and(|f| f.severity == Severity::Info));

        // Completed first → consistent, no finding.
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.completion_status", "completed", "0"),
                        set("cmi.success_status", "passed", "0"),
                    ],
                    "2004",
                ),
                RULE_COMPLETION_SUCCESS,
            ),
            0
        );

        // Regression: the *reverse* (and equally legal) order — passed THEN
        // completed — is a consistent final state and must NOT be flagged. The
        // old streaming check fired here (it saw passed before completed).
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.success_status", "passed", "0"),
                        set("cmi.completion_status", "completed", "0"),
                    ],
                    "2004",
                ),
                RULE_COMPLETION_SUCCESS,
            ),
            0
        );
    }

    #[test]
    fn objective_id_unique_flags_a_reused_id() {
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.objectives.0.id", "obj1", "0"),
                        set("cmi.objectives.1.id", "obj1", "0")
                    ],
                    "2004",
                ),
                RULE_OBJECTIVE_ID_UNIQUE,
            ),
            1
        );
        // Distinct ids are fine.
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.objectives.0.id", "obj1", "0"),
                        set("cmi.objectives.1.id", "obj2", "0")
                    ],
                    "2004",
                ),
                RULE_OBJECTIVE_ID_UNIQUE,
            ),
            0
        );
    }

    #[test]
    fn suspend_data_spm_is_version_aware() {
        let over_12 = "x".repeat(4097);
        // Over the 1.2 SPM (4096) → flagged for a 1.2 package...
        assert_eq!(
            count(
                &run(vec![set("cmi.suspend_data", &over_12, "0")], "12"),
                RULE_SUSPEND_DATA_SPM
            ),
            1
        );
        // ...but well within the 2004 SPM (64000), so not flagged there.
        assert_eq!(
            count(
                &run(vec![set("cmi.suspend_data", &over_12, "0")], "2004"),
                RULE_SUSPEND_DATA_SPM
            ),
            0
        );
        // Exactly at the 1.2 limit is fine.
        let at_12 = "x".repeat(4096);
        assert_eq!(
            count(
                &run(vec![set("cmi.suspend_data", &at_12, "0")], "12"),
                RULE_SUSPEND_DATA_SPM
            ),
            0
        );
    }

    /// An accepted GetValue with a return value — used to seed mode/credit reads.
    fn got(element: &str, value: &str) -> crate::session::ScormCall {
        crate::session::ScormCall {
            function: "GetValue".to_string(),
            args: vec![element.to_string()],
            return_value: Some(value.to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    #[test]
    fn exit_consistency_flags_suspend_without_suspend_data() {
        // Final exit is 'suspend' but no suspend_data written → flagged.
        assert_eq!(
            count(
                &run(vec![set("cmi.core.exit", "suspend", "0")], "12"),
                RULE_EXIT_CONSISTENCY,
            ),
            1
        );
        // Suspend with suspend_data written → consistent, no finding.
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.suspend_data", "state", "0"),
                        set("cmi.exit", "suspend", "0"),
                    ],
                    "2004",
                ),
                RULE_EXIT_CONSISTENCY,
            ),
            0
        );
        // A non-suspend exit is fine.
        assert_eq!(
            count(
                &run(vec![set("cmi.core.exit", "logout", "0")], "12"),
                RULE_EXIT_CONSISTENCY,
            ),
            0
        );
        // Suspend with an EMPTY suspend_data → still nothing to restore → flagged.
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.suspend_data", "", "0"),
                        set("cmi.exit", "suspend", "0"),
                    ],
                    "2004",
                ),
                RULE_EXIT_CONSISTENCY,
            ),
            1
        );
        // Suspend with state that is later cleared → final is empty → flagged.
        assert_eq!(
            count(
                &run(
                    vec![
                        set("cmi.exit", "suspend", "0"),
                        set("cmi.suspend_data", "state", "0"),
                        set("cmi.suspend_data", "", "0"),
                    ],
                    "2004",
                ),
                RULE_EXIT_CONSISTENCY,
            ),
            1
        );
    }

    #[test]
    fn interaction_response_flags_a_rejected_interaction_write() {
        // A learner_response the LMS rejected (type mismatch) → flagged.
        assert_eq!(
            count(
                &run(
                    vec![set("cmi.interactions.0.learner_response", "bogus", "406")],
                    "2004",
                ),
                RULE_INTERACTION_RESPONSE,
            ),
            1
        );
        // An accepted interaction write is not flagged.
        assert_eq!(
            count(
                &run(
                    vec![set("cmi.interactions.0.learner_response", "true", "0")],
                    "2004",
                ),
                RULE_INTERACTION_RESPONSE,
            ),
            0
        );
    }

    /// A store with one session per entry: the item launched, whether it is an asset, and
    /// the calls it made.
    fn launches(sessions: Vec<(&str, bool, Vec<crate::session::ScormCall>)>) -> SessionStore {
        let mut store = SessionStore::default();
        for (item, asset, calls) in sessions {
            store.start_session();
            let item = Some((item.to_string(), asset));
            store.record_session_start("id".to_string(), "name".to_string(), item);
            store.record_scorm(calls);
        }
        store
    }

    #[test]
    fn a_launched_lesson_without_a_scorm_session_is_not_tested() {
        use crate::rules::{verdict_tier, VerdictTier};
        let clean = || vec![init_call(), finish_call()];
        let last_error = crate::session::ScormCall {
            function: "LMSGetLastError".to_string(),
            ..init_call()
        };
        let refused = crate::session::ScormCall {
            args: vec!["x".to_string()],
            return_value: Some("false".to_string()),
            error_code: Some("201".to_string()),
            ..init_call()
        };
        let sessions_flagged = |store: &SessionStore| -> Vec<u64> {
            per_session(store.events(), "12", None)
                .into_iter()
                .filter(|(_, f)| f.iter().any(|f| f.rule_id == RULE_NO_SESSION))
                .map(|(id, _)| id)
                .collect()
        };
        // (launches, findings over the attempt, sessions that say so themselves)
        let cases = [
            // No calls at all, and none that opens a session.
            (vec![("a", false, vec![])], 1, vec![1]),
            (vec![("a", false, vec![last_error])], 1, vec![1]),
            // A refused Initialize (it takes an empty string) opens no session.
            (vec![("a", false, vec![refused])], 1, vec![1]),
            // Tested, and an asset, which makes no calls.
            (vec![("a", false, clean())], 0, vec![]),
            (vec![("a", true, vec![])], 0, vec![]),
            // One lesson of a course made no calls: the course isn't tested.
            (
                vec![("a", false, clean()), ("b", false, vec![])],
                1,
                vec![2],
            ),
            // A lesson tested on a second try counts as tested; its first session doesn't.
            (
                vec![("a", false, vec![]), ("a", false, clean())],
                0,
                vec![1],
            ),
        ];
        for (sessions, over_attempt, own) in cases {
            let store = launches(sessions);
            let findings = check(store.events(), "12", None, false);
            assert_eq!(count(&findings, RULE_NO_SESSION), over_attempt);
            let tier = verdict_tier(&findings, true);
            assert_eq!(tier == VerdictTier::NotTested, over_attempt > 0);
            assert_eq!(sessions_flagged(&store), own);
        }
        // Calls that were dropped can't be called missing.
        let store = launches(vec![("a", false, vec![])]);
        let findings = check(store.events(), "12", None, true);
        assert_eq!(count(&findings, RULE_NO_SESSION), 0);
    }

    #[test]
    fn writing_a_read_only_keyword_is_an_info_notice_not_an_interaction_error() {
        // The user-reported bug: content SET the read-only cmi.interactions._count keyword
        // (2004 → error 404). That is an unwritable-element refusal, NOT an invalid
        // interaction VALUE — it must be the informational RT-READONLY-WRITE, never the
        // RT-INTERACTION-RESPONSE Error that drove a false Non-conformant.
        let f = run(vec![set("cmi.interactions._count", "1", "404")], "2004");
        assert_eq!(count(&f, RULE_READONLY_WRITE), 1);
        assert_eq!(count(&f, RULE_INTERACTION_RESPONSE), 0);
        assert!(f
            .iter()
            .find(|x| x.rule_id == RULE_READONLY_WRITE)
            .is_some_and(|x| x.severity == Severity::Info));

        // End to end: a clean session whose only data-model event is that read-only write
        // is CONFORMANT — the Info notice never moves the verdict (the symptom fixed).
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            init_call(),
            set("cmi.interactions._count", "1", "404"),
            finish_call(),
        ]);
        let findings = check(store.events(), "2004", None, false);
        assert_eq!(count(&findings, RULE_READONLY_WRITE), 1);
        assert_eq!(
            crate::rules::verdict_tier(&findings, true),
            crate::rules::VerdictTier::Conformant
        );
    }

    #[test]
    fn read_only_and_keyword_writes_are_info_across_versions() {
        // 2004 read-only element (404), 1.2 read-only (403) and 1.2 keyword (402) all →
        // the informational RT-READONLY-WRITE, never an Error.
        assert_eq!(
            count(
                &run(vec![set("cmi.learner_id", "x", "404")], "2004"),
                RULE_READONLY_WRITE
            ),
            1
        );
        assert_eq!(
            count(
                &run(vec![set("cmi.core.student_id", "x", "403")], "12"),
                RULE_READONLY_WRITE
            ),
            1
        );
        // The 1.2 keyword case (402) is the read-only notice, NOT the interaction rule.
        let f12 = run(vec![set("cmi.interactions._count", "1", "402")], "12");
        assert_eq!(count(&f12, RULE_READONLY_WRITE), 1);
        assert_eq!(count(&f12, RULE_INTERACTION_RESPONSE), 0);
        // A genuine VALUE rejection (type mismatch, 406) is NOT a read-only write.
        assert_eq!(
            count(
                &run(
                    vec![set("cmi.interactions.0.learner_response", "bogus", "406")],
                    "2004"
                ),
                RULE_READONLY_WRITE
            ),
            0
        );
    }

    #[test]
    fn a_non_sequential_interaction_index_stays_an_error_not_a_read_only_info() {
        // Adversarial-review regression: SCORM 1.2 reuses error 402 for BOTH a keyword set
        // AND a non-sequential array index. cmi.interactions.1.id before index 0 is a
        // WRITABLE element the LMS rejected for a bad index (a real content fault — the
        // interaction record is lost), NOT a read-only write. It must stay
        // RT-INTERACTION-RESPONSE (Error → Non-conformant), never be demoted to the
        // RT-READONLY-WRITE Info (which would falsely read "conformant" and mislabel a
        // writable element as read-only).
        let f = run(vec![set("cmi.interactions.1.id", "q1", "402")], "12");
        assert_eq!(count(&f, RULE_INTERACTION_RESPONSE), 1);
        assert_eq!(count(&f, RULE_READONLY_WRITE), 0);
        // scorm-again >= 3.3.2 answers the same gapped write with 201 — same verdict.
        let f = run(vec![set("cmi.interactions.1.id", "q1", "201")], "12");
        assert_eq!(count(&f, RULE_INTERACTION_RESPONSE), 1);
        assert_eq!(count(&f, RULE_READONLY_WRITE), 0);

        // A clean session whose only data-model fault is that rejected write → Non-conformant.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            init_call(),
            set("cmi.interactions.1.id", "q1", "402"),
            finish_call(),
        ]);
        let findings = check(store.events(), "12", None, false);
        assert_eq!(count(&findings, RULE_INTERACTION_RESPONSE), 1);
        assert_eq!(count(&findings, RULE_READONLY_WRITE), 0);
        assert_eq!(
            crate::rules::verdict_tier(&findings, true),
            crate::rules::VerdictTier::NonConformant
        );
    }

    #[test]
    fn nav_request_flags_a_rejected_navigation_request() {
        assert_eq!(
            count(
                &run(vec![set("adl.nav.request", "bogus", "406")], "2004"),
                RULE_NAV_REQUEST,
            ),
            1
        );
        // A legal, accepted navigation request is not flagged.
        assert_eq!(
            count(
                &run(vec![set("adl.nav.request", "continue", "0")], "2004"),
                RULE_NAV_REQUEST,
            ),
            0
        );
    }

    #[test]
    fn credit_mode_flags_tracking_writes_in_browse_mode() {
        // Content read mode='browse' then wrote a score → flagged once.
        assert_eq!(
            count(
                &run(
                    vec![
                        got("cmi.mode", "browse"),
                        set("cmi.score.scaled", "0.9", "0"),
                        set("cmi.completion_status", "completed", "0"),
                    ],
                    "2004",
                ),
                RULE_CREDIT_MODE,
            ),
            1 // one per session, not per tracking write
        );
        // no-credit likewise.
        assert_eq!(
            count(
                &run(
                    vec![
                        got("cmi.core.credit", "no-credit"),
                        set("cmi.core.lesson_status", "passed", "0"),
                    ],
                    "12",
                ),
                RULE_CREDIT_MODE,
            ),
            1
        );
        // The Phase-1 reality: normal mode + credit → never flagged (dormant rule).
        assert_eq!(
            count(
                &run(
                    vec![
                        got("cmi.mode", "normal"),
                        set("cmi.score.scaled", "0.9", "0"),
                    ],
                    "2004",
                ),
                RULE_CREDIT_MODE,
            ),
            0
        );
    }

    #[test]
    fn mastery_score_flags_an_inconsistent_status_informational_only() {
        // Passed below mastery → informational finding (Info, doesn't move verdict).
        let findings = run_with_mastery(
            vec![
                set("cmi.core.score.raw", "50", "0"),
                set("cmi.core.lesson_status", "passed", "0"),
            ],
            "12",
            80.0,
        );
        assert_eq!(count(&findings, RULE_MASTERY_SCORE), 1);
        assert!(findings
            .iter()
            .find(|f| f.rule_id == RULE_MASTERY_SCORE)
            .is_some_and(|f| f.severity == Severity::Info));

        // Failed at/above mastery → also flagged.
        assert_eq!(
            count(
                &run_with_mastery(
                    vec![
                        set("cmi.core.score.raw", "90", "0"),
                        set("cmi.core.lesson_status", "failed", "0"),
                    ],
                    "12",
                    80.0,
                ),
                RULE_MASTERY_SCORE,
            ),
            1
        );

        // Consistent (passed at/above mastery) → no finding.
        assert_eq!(
            count(
                &run_with_mastery(
                    vec![
                        set("cmi.core.score.raw", "85", "0"),
                        set("cmi.core.lesson_status", "passed", "0"),
                    ],
                    "12",
                    80.0,
                ),
                RULE_MASTERY_SCORE,
            ),
            0
        );

        // Not applicable to 2004 (rule is SCORM 1.2 scoped).
        assert_eq!(
            count(
                &run_with_mastery(
                    vec![
                        set("cmi.core.score.raw", "50", "0"),
                        set("cmi.core.lesson_status", "passed", "0"),
                    ],
                    "2004",
                    80.0,
                ),
                RULE_MASTERY_SCORE,
            ),
            0
        );
    }
}
