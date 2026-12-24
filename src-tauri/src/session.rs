//! Canonical session-event store: the ordered, timestamped, per-session event
//! log that every transport feeds and every view reads. The product's spine
//! (FR-SES-01). Rust owns it, so it survives a webview reload — the UI just
//! re-fetches. Phase 1 feeds it captured SCORM API calls over IPC.

use serde::{Deserialize, Serialize};

/// Which spec transport produced an event. Phase 1 is SCORM only; the HTTP-based
/// transports (xAPI/cmi5/AICC) join in later phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Scorm,
}

/// What an event in the log is. Captured API calls are the default; lifecycle
/// markers (reset, force-kill) are explicit events too, so the log stays a
/// complete, auditable record (FR-SES-01/05), the projections can scope to the
/// current attempt (a reset is an attempt boundary), and a force-kill marks its
/// session ended abnormally rather than relying on a synthetic `Terminate` —
/// which would falsely read as a clean termination (Prime Directive 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    /// A captured SCORM API call.
    ScormCall,
    /// A launch began (FR-UI-06 auditability): the session-control surface acted —
    /// a unit was launched with a chosen simulated-learner identity. Recorded so
    /// every state-changing control (launch-with-identity, reset, force-kill) leaves
    /// an explicit, auditable mark. Not a SCORM call: only RT-NO-SESSION looks at it.
    SessionStart,
    /// The user reset to a fresh attempt (SES-05) — an attempt boundary.
    Reset,
    /// The user force-killed the session (LCH-04) — abnormal termination.
    ForceKill,
    /// The inspector closed the lesson: Terminate, Reset, or another launch. It comes
    /// after the last calls the lesson made as it closed, so nothing more can follow.
    Closed,
    /// Conformica truncated capture for this package: a call storm or oversized
    /// values exceeded the per-session capture budget, so the log (and the
    /// verdict derived from it) reflect only the captured prefix. Recorded so
    /// the truncation is never silent (Prime Directives 1 & 2).
    CaptureTruncated,
}

/// A captured SCORM API call as the content frame observed it, before the store
/// stamps it with ordering and session metadata.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ScormCall {
    pub function: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub return_value: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    /// Call time in ms since the Unix epoch, observed in the content frame (the
    /// authoritative call time; the store doesn't overwrite it on receipt).
    pub timestamp_ms: u64,
}

/// One ordered, stored event. `seq` is a store-wide monotonic ordinal so views
/// and reports render in a stable, gap-free order (FR-SES-01/02).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionEvent {
    pub seq: u64,
    pub session_id: u64,
    pub transport: Transport,
    pub kind: EventKind,
    pub timestamp_ms: u64,
    pub function: String,
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

/// Per-captured-value CHAR cap. A single SCORM value (e.g. `suspend_data`) longer
/// than this is truncated for storage. Capped by *characters*, not bytes, and kept
/// above the 64000-char 2004 SPM, so a length-based check (which counts chars) on a
/// truncated multibyte value still sees an over-limit length — truncation can't
/// mask an SPM violation (Prime Directive 1). Bounds the memory one oversized write
/// can pin to ~4× this in bytes (Prime Directive 2).
const MAX_EVENT_VALUE_CHARS: usize = 70_000;

/// Fixed per-event cost folded into the capture budget, so a storm of tiny or
/// zero-byte calls (e.g. `LMSGetLastError`) still consumes the budget and can't
/// grow the event count without bound (Prime Directive 2).
const EVENT_OVERHEAD_BYTES: u64 = 256;

/// Per-call captured-argument cap. SCORM API methods take at most two arguments;
/// this bounds the per-call work so one hostile call carrying thousands of args
/// can't be materialized before the budget is consulted.
const MAX_CALL_ARGS: usize = 16;

/// Total captured-bytes budget for one package's session log (across all sessions
/// — the log is append-only per package). A call storm or many oversized values
/// would otherwise grow it without bound; once the budget is reached capture stops
/// and a [`EventKind::CaptureTruncated`] marker is recorded, which forces the
/// verdict to Indeterminate (Prime Directives 1 & 2).
const MAX_CAPTURE_BYTES: u64 = 32 * 1024 * 1024;

/// Truncate a captured value to [`MAX_EVENT_VALUE_CHARS`] characters, appending a
/// visible note (never a silent cap). Short values pass through unchanged.
fn cap_value(s: String) -> String {
    let count = s.chars().count();
    if count <= MAX_EVENT_VALUE_CHARS {
        return s;
    }
    let mut out: String = s.chars().take(MAX_EVENT_VALUE_CHARS).collect();
    out.push_str(&format!("…[truncated by Conformica: {count} chars]"));
    out
}

/// The label of a [`EventKind::Closed`] marker whose lesson didn't close in time.
pub const CLOSED_LATE: &str = "(closed, but not in time)";

/// The append-only event log plus the current session counter. A new launch
/// starts a new session; events accumulate across sessions in one ordered log.
#[derive(Default)]
pub struct SessionStore {
    events: Vec<SessionEvent>,
    current_session: u64,
    next_seq: u64,
    /// Running total of captured value bytes, against [`MAX_CAPTURE_BYTES`].
    captured_bytes: u64,
    /// Set once the budget is hit; further captured calls are dropped (the
    /// `CaptureTruncated` marker is already in the log).
    capture_truncated: bool,
}

impl SessionStore {
    /// Begin a new session (one launch). Returns the new session id; subsequent
    /// recorded calls are tagged with it.
    pub fn start_session(&mut self) -> u64 {
        self.current_session += 1;
        self.current_session
    }

    /// Record a session-start marker for the current session (FR-UI-06): a launch
    /// with its simulated-learner identity, so the learner editor's effect — like
    /// reset and force-kill — leaves an explicit, auditable event. Call right after
    /// [`start_session`](Self::start_session) so it carries the new session id and
    /// precedes the SCO's first call. It timestamps the launch and freezes the
    /// identity into the record. `item` is the manifest item launched and whether it is an asset, which
    /// makes no SCORM calls (`runtime::RULE_NO_SESSION`). Returns the stored marker for
    /// the live UI stream.
    pub fn record_session_start(
        &mut self,
        learner_id: String,
        learner_name: String,
        item: Option<(String, bool)>,
    ) -> SessionEvent {
        let mut args = vec![learner_id, learner_name];
        if let Some((identifier, asset)) = item {
            args.push(cap_value(identifier));
            args.push(if asset { "asset" } else { "sco" }.to_string());
        }
        let event = SessionEvent {
            seq: self.next_seq,
            session_id: self.current_session,
            transport: Transport::Scorm,
            kind: EventKind::SessionStart,
            timestamp_ms: 0,
            function: "(session start)".to_string(),
            args,
            return_value: None,
            error_code: None,
        };
        self.next_seq += 1;
        self.events.push(event.clone());
        event
    }

    /// Append captured SCORM calls in order, stamping each with a monotonic
    /// `seq` and the current session id. Returns the newly stored events (for
    /// the live UI stream). Ordering is receipt order, which — because the
    /// bridge serializes batches through one IPC channel — is call order.
    pub fn record_scorm(&mut self, calls: Vec<ScormCall>) -> Vec<SessionEvent> {
        let mut stored = Vec::with_capacity(calls.len());
        for call in calls {
            // The budget was already hit this package; drop the storm's tail (the
            // truncation marker is in the log and the verdict reflects it).
            if self.capture_truncated {
                break;
            }
            // Truncate any oversized value, and cap the argument count, for storage
            // (visible, not silent) before measuring what will actually be kept — so
            // one hostile call can't be fully materialized past the budget.
            let args: Vec<String> = call
                .args
                .into_iter()
                .take(MAX_CALL_ARGS)
                .map(cap_value)
                .collect();
            let return_value = call.return_value.map(cap_value);
            let size = EVENT_OVERHEAD_BYTES
                + call.function.len() as u64
                + args.iter().map(|s| s.len() as u64).sum::<u64>()
                + return_value.as_deref().map_or(0, |s| s.len() as u64)
                + call.error_code.as_deref().map_or(0, |s| s.len() as u64);
            // Stop before the append-only log can exceed the budget; record one
            // marker so the log and the derived verdict are honest about the gap.
            if self.captured_bytes.saturating_add(size) > MAX_CAPTURE_BYTES {
                self.capture_truncated = true;
                stored.push(self.marker(EventKind::CaptureTruncated, "(capture truncated)"));
                break;
            }
            self.captured_bytes += size;
            let event = SessionEvent {
                seq: self.next_seq,
                session_id: self.current_session,
                transport: Transport::Scorm,
                kind: EventKind::ScormCall,
                timestamp_ms: call.timestamp_ms,
                function: call.function,
                args,
                return_value,
                error_code: call.error_code,
            };
            self.next_seq += 1;
            self.events.push(event.clone());
            stored.push(event);
        }
        stored
    }

    /// Record a reset-to-fresh-attempt marker (SES-05) and begin the new
    /// attempt's session. The marker is the last event of the attempt being
    /// reset; everything after it is the fresh attempt that [`current_attempt`]
    /// scopes the projections to. The full log is preserved for audit. Returns
    /// the stored marker for the live UI stream.
    pub fn record_reset(&mut self) -> SessionEvent {
        // Just a boundary marker; the next launch's `start_session` begins the
        // fresh attempt's session, so session ids stay gap-free.
        self.marker(EventKind::Reset, "(reset)")
    }

    /// Record a force-kill marker (LCH-04): the current session ended abnormally
    /// (the SCO was torn down without `Terminate`/`LMSFinish`). Does not start a
    /// new session — a later launch or reset does. Returns the stored marker.
    pub fn record_force_kill(&mut self) -> SessionEvent {
        self.marker(EventKind::ForceKill, "(force-kill)")
    }

    /// Record that the inspector closed the current session's lesson (LCH-04), after the
    /// calls the lesson made as it closed. `timed_out`: it didn't close in time, so calls
    /// may be missing. Returns the stored marker.
    pub fn record_closed(&mut self, timed_out: bool) -> SessionEvent {
        self.marker(
            EventKind::Closed,
            if timed_out { CLOSED_LATE } else { "(closed)" },
        )
    }

    /// Append a lifecycle marker for the current session and advance `seq`.
    fn marker(&mut self, kind: EventKind, label: &str) -> SessionEvent {
        let event = SessionEvent {
            seq: self.next_seq,
            session_id: self.current_session,
            transport: Transport::Scorm,
            kind,
            timestamp_ms: 0,
            function: label.to_string(),
            args: Vec::new(),
            return_value: None,
            error_code: None,
        };
        self.next_seq += 1;
        self.events.push(event.clone());
        event
    }

    /// The whole ordered log — what the UI fetches on load or after a reload.
    pub fn events(&self) -> &[SessionEvent] {
        &self.events
    }

    /// Events with `seq >= since`, for an incremental fetch after a missed
    /// stream update.
    pub fn events_since(&self, since: u64) -> &[SessionEvent] {
        let start = self.events.partition_point(|event| event.seq < since);
        &self.events[start..]
    }

    /// Clear the store for a freshly loaded package. The canonical store is
    /// per-package: one package's captured calls (and the findings / CMI model
    /// derived from them) must never bleed into the next, so a new load starts
    /// from an empty log with session and seq numbering reset. Sessions *within*
    /// one package still accumulate — see [`start_session`](Self::start_session).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Whether anything with runtime behaviour ran in these events: a call came in, or a unit
/// that isn't a declared asset was launched.
pub fn launched(events: &[SessionEvent]) -> bool {
    events.iter().any(|e| match e.kind {
        EventKind::SessionStart => e.args.get(3).is_none_or(|kind| kind != "asset"),
        kind => kind == EventKind::ScormCall,
    })
}

/// The slice of events belonging to the current attempt: everything after the
/// most recent reset marker, or all events if there has been no reset. The
/// data-model, resume, and conformance projections scope to this so a reset
/// yields a genuinely fresh attempt (empty data model, `entry="ab-initio"`,
/// findings about this attempt only) while the full log stays intact for audit
/// (SES-05). The reset marker itself stays in the log, before the slice.
pub fn current_attempt(events: &[SessionEvent]) -> &[SessionEvent] {
    match events.iter().rposition(|e| e.kind == EventKind::Reset) {
        Some(i) => &events[i + 1..],
        None => events,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(function: &str, ms: u64) -> ScormCall {
        ScormCall {
            function: function.to_string(),
            args: Vec::new(),
            return_value: None,
            error_code: None,
            timestamp_ms: ms,
        }
    }

    fn big_set(value: &str) -> ScormCall {
        ScormCall {
            function: "LMSSetValue".to_string(),
            args: vec!["cmi.suspend_data".to_string(), value.to_string()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    // APP-04: a single oversized value is truncated for storage, never held whole.
    #[test]
    fn oversized_value_is_truncated_not_stored_whole() {
        let mut store = SessionStore::default();
        store.start_session();
        let huge = "x".repeat(300 * 1024); // 307200 chars, over MAX_EVENT_VALUE_CHARS
        store.record_scorm(vec![big_set(&huge)]);
        let stored = &store.events()[0].args[1];
        assert!(stored.chars().count() < huge.chars().count());
        assert!(stored.chars().count() <= MAX_EVENT_VALUE_CHARS + 64); // cap + note
        assert!(stored.contains("truncated by Conformica"));
        // Length-based rules (e.g. the suspend_data SPM) still see an over-limit
        // value — truncation doesn't mask the violation (Prime Directive 1).
        assert!(stored.chars().count() > 64_000);
    }

    // APP-04 / Prime Directive 1: a multibyte (CJK/emoji) value must keep its CHAR
    // count above the 64000 SPM after the cap — a byte cap would have masked it.
    #[test]
    fn multibyte_value_stays_above_the_spm_char_count() {
        let mut store = SessionStore::default();
        store.start_session();
        // 64001 three-byte chars (~187 KB): over the SPM, under the char cap, so it
        // is stored untruncated with its full char count.
        store.record_scorm(vec![big_set(&"あ".repeat(64_001))]);
        assert_eq!(store.events()[0].args[1].chars().count(), 64_001);
        // A value over the char cap truncates but stays above the SPM.
        store.record_scorm(vec![big_set(&"あ".repeat(100_000))]);
        let stored = &store.events()[1].args[1];
        assert!(stored.chars().count() > 64_000);
        assert!(stored.contains("truncated by Conformica"));
    }

    // APP-04: a call storm is capped at the byte budget with a visible marker,
    // and the store never grows without bound (Prime Directive 2).
    #[test]
    fn a_call_storm_is_capped_with_a_truncation_marker() {
        let mut store = SessionStore::default();
        store.start_session();
        let val = "y".repeat(MAX_EVENT_VALUE_CHARS); // ~70 KB each
        let storm: Vec<ScormCall> = (0..600).map(|_| big_set(&val)).collect();
        store.record_scorm(storm);
        let captured: u64 = store
            .events()
            .iter()
            .map(|e| e.args.iter().map(|s| s.len() as u64).sum::<u64>())
            .sum();
        // Bounded to roughly the budget (plus at most one final over-budget event).
        assert!(captured <= MAX_CAPTURE_BYTES + (MAX_EVENT_VALUE_CHARS as u64 * 4));
        assert!(store
            .events()
            .iter()
            .any(|e| e.kind == EventKind::CaptureTruncated));
        // Once truncated, a later batch records nothing more — the storm tail is
        // dropped rather than re-growing the log.
        assert!(store.record_scorm(vec![big_set(&val)]).is_empty());
    }

    // APP-04: a storm of zero-payload calls is bounded by the per-event overhead,
    // not just the byte budget (Prime Directive 2).
    #[test]
    fn zero_byte_call_storm_is_bounded_by_overhead() {
        let mut store = SessionStore::default();
        store.start_session();
        let storm: Vec<ScormCall> = (0..400_000).map(|_| call("LMSGetLastError", 0)).collect();
        store.record_scorm(storm);
        assert!(store
            .events()
            .iter()
            .any(|e| e.kind == EventKind::CaptureTruncated));
        // Bounded: budget / overhead, not the 400k calls offered.
        assert!((store.events().len() as u64) < MAX_CAPTURE_BYTES / EVENT_OVERHEAD_BYTES + 2);
    }

    #[test]
    fn records_in_order_with_monotonic_seq_and_session_id() {
        let mut store = SessionStore::default();
        let sid = store.start_session();
        assert_eq!(sid, 1);
        let stored = store.record_scorm(vec![call("LMSInitialize", 10), call("LMSSetValue", 20)]);
        assert_eq!(stored.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![0, 1]);
        assert!(stored.iter().all(|e| e.session_id == 1));
        assert_eq!(store.events()[0].function, "LMSInitialize");
        assert_eq!(store.events()[1].timestamp_ms, 20);
    }

    #[test]
    fn a_hundred_call_burst_keeps_order() {
        let mut store = SessionStore::default();
        store.start_session();
        let calls: Vec<ScormCall> = (0..100).map(|n| call("LMSSetValue", n)).collect();
        let stored = store.record_scorm(calls);
        assert_eq!(stored.len(), 100);
        assert!(stored.windows(2).all(|w| w[1].seq == w[0].seq + 1));
        assert_eq!(store.events().last().unwrap().seq, 99);
    }

    #[test]
    fn events_accumulate_across_sessions_in_one_log() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![call("LMSInitialize", 1)]);
        let second = store.start_session();
        store.record_scorm(vec![call("LMSInitialize", 2)]);
        assert_eq!(second, 2);
        assert_eq!(store.events().len(), 2);
        assert_eq!(store.events()[0].session_id, 1);
        assert_eq!(store.events()[1].session_id, 2);
        // seq stays monotonic across sessions.
        assert_eq!(store.events()[1].seq, 1);
    }

    #[test]
    fn reset_clears_the_log_and_restarts_numbering() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![call("LMSInitialize", 1), call("LMSFinish", 2)]);
        assert!(!store.events().is_empty());

        store.reset();
        assert!(store.events().is_empty());

        // A newly loaded package numbers sessions and seqs from the start again,
        // so the prior package's seq-space can't collide with the new one (which
        // would corrupt the UI's merge-by-seq reconciliation).
        let sid = store.start_session();
        assert_eq!(sid, 1);
        let stored = store.record_scorm(vec![call("LMSInitialize", 3)]);
        assert_eq!(stored[0].seq, 0);
        assert_eq!(stored[0].session_id, 1);
    }

    #[test]
    fn record_reset_marks_a_boundary_in_the_log() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![call("LMSInitialize", 1), call("LMSFinish", 2)]);
        let marker = store.record_reset();
        assert_eq!(marker.kind, EventKind::Reset);
        assert_eq!(marker.session_id, 1); // belongs to the attempt being reset
                                          // The next launch starts the fresh attempt's session (gap-free).
        store.start_session();
        let stored = store.record_scorm(vec![call("LMSInitialize", 3)]);
        assert_eq!(stored[0].session_id, 2);
        // The reset marker stays in the log; seq stays monotonic across it.
        assert_eq!(store.events().len(), 4);
        assert!(store.events().iter().any(|e| e.kind == EventKind::Reset));
    }

    #[test]
    fn current_attempt_is_everything_after_the_last_reset() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![call("LMSSetValue", 1)]); // attempt 1
        store.record_reset();
        store.record_scorm(vec![call("LMSInitialize", 2)]); // attempt 2
        let attempt = current_attempt(store.events());
        // Only the post-reset attempt's events; the reset marker is excluded.
        assert_eq!(attempt.len(), 1);
        assert_eq!(attempt[0].function, "LMSInitialize");
    }

    #[test]
    fn current_attempt_is_all_events_without_a_reset() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![call("LMSInitialize", 1), call("LMSFinish", 2)]);
        assert_eq!(current_attempt(store.events()).len(), 2);
    }

    #[test]
    fn record_force_kill_marks_the_current_session_without_advancing_it() {
        let mut store = SessionStore::default();
        let sid = store.start_session();
        store.record_scorm(vec![call("LMSInitialize", 1)]);
        let marker = store.record_force_kill();
        assert_eq!(marker.kind, EventKind::ForceKill);
        assert_eq!(marker.session_id, sid); // the killed session
                                            // No new session started; the kill is in the log.
        assert_eq!(store.events().last().unwrap().kind, EventKind::ForceKill);
    }

    #[test]
    fn session_start_marker_records_the_learner_for_audit() {
        let mut store = SessionStore::default();
        let id = store.start_session();
        let marker = store.record_session_start("learner-7".to_string(), "Ada".to_string(), None);
        assert_eq!(marker.kind, EventKind::SessionStart);
        assert_eq!(marker.session_id, id);
        assert_eq!(marker.args, vec!["learner-7", "Ada"]); // FR-UI-06 audit payload
        assert_eq!(store.events()[0].kind, EventKind::SessionStart);
        // It is not a SCORM call: it precedes the SCO's first call and doesn't grow
        // the call record beyond the marker + the real call.
        store.record_scorm(vec![call("LMSInitialize", 1)]);
        assert_eq!(store.events().len(), 2);
        assert_eq!(store.events()[1].kind, EventKind::ScormCall);
    }

    #[test]
    fn events_since_returns_the_tail() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm((0..5).map(|n| call("LMSSetValue", n)).collect());
        assert_eq!(store.events_since(3).len(), 2);
        assert_eq!(store.events_since(3)[0].seq, 3);
        assert_eq!(store.events_since(0).len(), 5);
        assert_eq!(store.events_since(99).len(), 0);
    }
}
