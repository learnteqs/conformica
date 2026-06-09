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
    pub timestamp_ms: u64,
    pub function: String,
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

/// The append-only event log plus the current session counter. A new launch
/// starts a new session; events accumulate across sessions in one ordered log.
#[derive(Default)]
pub struct SessionStore {
    events: Vec<SessionEvent>,
    current_session: u64,
    next_seq: u64,
}

impl SessionStore {
    /// Begin a new session (one launch). Returns the new session id; subsequent
    /// recorded calls are tagged with it.
    pub fn start_session(&mut self) -> u64 {
        self.current_session += 1;
        self.current_session
    }

    /// Append captured SCORM calls in order, stamping each with a monotonic
    /// `seq` and the current session id. Returns the newly stored events (for
    /// the live UI stream). Ordering is receipt order, which — because the
    /// bridge serializes batches through one IPC channel — is call order.
    pub fn record_scorm(&mut self, calls: Vec<ScormCall>) -> Vec<SessionEvent> {
        let mut stored = Vec::with_capacity(calls.len());
        for call in calls {
            let event = SessionEvent {
                seq: self.next_seq,
                session_id: self.current_session,
                transport: Transport::Scorm,
                timestamp_ms: call.timestamp_ms,
                function: call.function,
                args: call.args,
                return_value: call.return_value,
                error_code: call.error_code,
            };
            self.next_seq += 1;
            self.events.push(event.clone());
            stored.push(event);
        }
        stored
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
