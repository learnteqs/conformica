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
    /// The element's content-side permission: `"wo"` (write-only) or `"rw"`
    /// (read/write). Read-only elements never appear here — content can't write
    /// them, so they produce no accepted `SetValue` (FR-UI-03 permission display).
    pub permission: &'static str,
    pub writes: Vec<CmiWrite>,
}

/// `Set` is the only call that writes data; both spec spellings.
fn is_set(function: &str) -> bool {
    function == "LMSSetValue" || function == "SetValue"
}

/// Content-side permission of a data-model element, for `version` (`"12"`/`"2004"`).
/// `session_time` and `exit` are write-only in both versions (content sets them but
/// can't read them back — error 404/405). The whole `cmi.interactions.*` group is
/// write-only in **SCORM 1.2** (a read returns error 405) but read/write in 2004, so
/// the label depends on the version. Everything else content can successfully set is
/// read/write. (Read-only elements are unreachable here; a write to one is rejected,
/// so it's never data.)
fn permission(element: &str, version: &str) -> &'static str {
    match element {
        "cmi.core.session_time" | "cmi.session_time" | "cmi.core.exit" | "cmi.exit" => "wo",
        e if version == "12" && e.starts_with("cmi.interactions.") => "wo",
        _ => "rw",
    }
}

/// Project successful `SetValue` calls into the data-model tree: one entry per
/// element (sorted by path), each with its current value and write history. A
/// write counts only if the LMS accepted it (error code "0") — a rejected write
/// (read-only / bad type) isn't data. `version` (`"12"`/`"2004"`) selects the
/// content-side permission for elements that differ across versions (1.2 interactions
/// are write-only; see [`permission`]).
pub fn project(events: &[SessionEvent], version: &str) -> Vec<CmiElement> {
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
                permission: permission(element, version),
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

/// The LMS-accumulated `total_time` for the current attempt (SES-05).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TotalTime {
    /// The element this is (`cmi.core.total_time` for 1.2, `cmi.total_time` for 2004).
    pub element: String,
    /// Accumulated time, formatted in the version's duration format.
    pub value: String,
    /// How many sessions contributed a `session_time`.
    pub sessions: usize,
}

/// Accumulated `total_time` across the current attempt's sessions: the sum of
/// each session's last reported `session_time`. scorm-again exposes no running
/// total (it accumulates only at termination), so Conformica derives it from the
/// captured writes — scoped to the current attempt, so a reset starts it over.
/// Returns `None` when no `session_time` was written, or when a value isn't a
/// fixed-length duration we can sum without lying (ISO-8601 years/months have no
/// fixed second count — we report no total rather than a fabricated one).
pub fn total_time(events: &[SessionEvent]) -> Option<TotalTime> {
    let events = current_attempt(events);
    let mut is_2004: Option<bool> = None;
    // Last session_time value per session (a session may write it repeatedly; the
    // final value before it ends is that session's time). BTreeMap keeps it stable.
    let mut by_session: BTreeMap<u64, String> = BTreeMap::new();
    for event in events {
        if !is_set(&event.function) || event.error_code.as_deref().unwrap_or("0") != "0" {
            continue;
        }
        let Some(element) = event.args.first() else {
            continue;
        };
        // A package is a single SCORM version (the wrapper instantiates exactly
        // one API), so every session_time shares one spelling — the element name
        // tells us the version; mixing 1.2 and 2004 in an attempt can't arise.
        let v2004 = match element.as_str() {
            "cmi.core.session_time" => false,
            "cmi.session_time" => true,
            _ => continue,
        };
        is_2004 = Some(v2004);
        by_session.insert(
            event.session_id,
            event.args.get(1).cloned().unwrap_or_default(),
        );
    }
    let is_2004 = is_2004?;
    let mut total = 0.0_f64;
    for value in by_session.values() {
        total += parse_duration_seconds(value, is_2004)?;
    }
    // Report no total rather than a saturated/garbage one if the sum can't be
    // represented (an absurd-large or non-finite value from a malformed duration
    // scorm-again happened to accept) — consistent with not fabricating a total,
    // and keeps the centisecond cast in range (Prime Directives 2 & 4).
    if !total.is_finite() || total * 100.0 >= u64::MAX as f64 {
        return None;
    }
    Some(TotalTime {
        element: if is_2004 {
            "cmi.total_time"
        } else {
            "cmi.core.total_time"
        }
        .to_string(),
        value: format_duration(total, is_2004),
        sessions: by_session.len(),
    })
}

/// Parse a SCORM duration to seconds. `None` if it isn't a fixed-length duration.
fn parse_duration_seconds(value: &str, is_2004: bool) -> Option<f64> {
    if is_2004 {
        parse_iso8601_seconds(value)
    } else {
        parse_hms_seconds(value)
    }
}

/// 1.2 CMITimespan `HH…:MM:SS[.SS]` → seconds. Strict on shape (three numeric,
/// colon-separated fields); lenient on ranges, matching scorm-again.
fn parse_hms_seconds(value: &str) -> Option<f64> {
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let s: f64 = parts[2].parse().ok()?;
    if h < 0.0 || m < 0.0 || s < 0.0 {
        return None;
    }
    Some(h * 3600.0 + m * 60.0 + s)
}

/// 2004 ISO-8601 duration `P[nD]T[nH][nM][nS]` → seconds. `None` for year/month
/// components (`Y`, or `M` before `T`) — they have no fixed second count.
fn parse_iso8601_seconds(value: &str) -> Option<f64> {
    let rest = value.strip_prefix('P')?;
    let (date_part, time_part) = rest.split_once('T').unwrap_or((rest, ""));
    let mut seconds = 0.0_f64;
    // Date part: only days are summable; years/months are not.
    accumulate_components(date_part, &mut seconds, |unit| match unit {
        'D' => Some(86400.0),
        _ => None,
    })?;
    // Time part: hours, minutes, seconds.
    accumulate_components(time_part, &mut seconds, |unit| match unit {
        'H' => Some(3600.0),
        'M' => Some(60.0),
        'S' => Some(1.0),
        _ => None,
    })?;
    Some(seconds)
}

/// Walk `number+unit` pairs, adding `number * scale(unit)` to `seconds`. `None`
/// on a malformed number, an unhandled/year/month unit, or a trailing number
/// without a unit.
fn accumulate_components(
    part: &str,
    seconds: &mut f64,
    scale: impl Fn(char) -> Option<f64>,
) -> Option<()> {
    let mut num = String::new();
    for ch in part.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            *seconds += n * scale(ch)?;
        }
    }
    num.is_empty().then_some(())
}

/// Format accumulated seconds in the version's duration format. Rounded to
/// centiseconds (the 1.2 `.SS` precision; realistic 2004 session times match).
fn format_duration(total: f64, is_2004: bool) -> String {
    let cs = (total.max(0.0) * 100.0).round() as u64;
    let (h, m, s_cs) = (cs / 360_000, (cs / 6_000) % 60, cs % 6_000);
    if is_2004 {
        if cs == 0 {
            return "PT0S".to_string();
        }
        let mut out = String::from("PT");
        if h > 0 {
            out.push_str(&format!("{h}H"));
        }
        if m > 0 {
            out.push_str(&format!("{m}M"));
        }
        if s_cs > 0 {
            out.push_str(&format!("{}S", fmt_centiseconds(s_cs, false)));
        }
        out
    } else {
        format!("{h:02}:{m:02}:{}", fmt_centiseconds(s_cs, true))
    }
}

/// Render centiseconds (0..6000) as `SS[.SS]`; `pad` zero-pads the whole part to
/// two digits (1.2). Trailing-zero fraction is dropped.
fn fmt_centiseconds(s_cs: u64, pad: bool) -> String {
    let (whole, frac) = (s_cs / 100, s_cs % 100);
    let whole = if pad {
        format!("{whole:02}")
    } else {
        whole.to_string()
    };
    if frac == 0 {
        whole
    } else if frac % 10 == 0 {
        format!("{whole}.{}", frac / 10)
    } else {
        format!("{whole}.{frac:02}")
    }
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
        project_of_version(calls, "12")
    }

    fn project_of_version(calls: Vec<ScormCall>, version: &str) -> Vec<CmiElement> {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(calls);
        project(store.events(), version)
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
        assert!(project(&[], "12").is_empty());
    }

    #[test]
    fn projects_each_elements_content_permission() {
        let model = project_of(vec![
            set("cmi.core.lesson_status", "completed", "0"),
            set("cmi.core.session_time", "00:10:00", "0"),
            set("cmi.core.exit", "suspend", "0"),
        ]);
        let perm = |el: &str| model.iter().find(|e| e.element == el).unwrap().permission;
        assert_eq!(perm("cmi.core.lesson_status"), "rw");
        assert_eq!(perm("cmi.core.session_time"), "wo"); // write-only
        assert_eq!(perm("cmi.core.exit"), "wo"); // write-only
    }

    #[test]
    fn interactions_are_write_only_in_1_2_but_read_write_in_2004() {
        // SCORM 1.2 interactions are write-only (a read returns 405); the browser must
        // not advertise them as read/write. 2004 interactions are read/write. The
        // permission label therefore depends on the package version.
        let v12 = project_of_version(
            vec![
                set("cmi.interactions.0.id", "q1", "0"),
                set("cmi.interactions.0.student_response", "a", "0"),
            ],
            "12",
        );
        let perm12 = |el: &str| v12.iter().find(|e| e.element == el).unwrap().permission;
        assert_eq!(perm12("cmi.interactions.0.id"), "wo");
        assert_eq!(perm12("cmi.interactions.0.student_response"), "wo");

        let v2004 = project_of_version(
            vec![
                set("cmi.interactions.0.id", "q1", "0"),
                set("cmi.interactions.0.learner_response", "a", "0"),
            ],
            "2004",
        );
        let perm2004 = |el: &str| v2004.iter().find(|e| e.element == el).unwrap().permission;
        assert_eq!(perm2004("cmi.interactions.0.id"), "rw");
        assert_eq!(perm2004("cmi.interactions.0.learner_response"), "rw");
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
        assert!(project(store.events(), "12").is_empty());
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

    fn store_with(sessions: &[Vec<ScormCall>]) -> SessionStore {
        let mut store = SessionStore::default();
        for calls in sessions {
            store.start_session();
            store.record_scorm(calls.clone());
        }
        store
    }

    #[test]
    fn total_time_sums_session_times_across_12_sessions() {
        let store = store_with(&[
            vec![set("cmi.core.session_time", "00:10:00", "0")],
            vec![set("cmi.core.session_time", "00:05:30", "0")],
        ]);
        let t = total_time(store.events()).unwrap();
        assert_eq!(t.element, "cmi.core.total_time");
        assert_eq!(t.value, "00:15:30");
        assert_eq!(t.sessions, 2);
    }

    #[test]
    fn total_time_handles_12_fractional_seconds() {
        let store = store_with(&[vec![set("cmi.core.session_time", "01:30:45.5", "0")]]);
        assert_eq!(total_time(store.events()).unwrap().value, "01:30:45.5");
    }

    #[test]
    fn total_time_uses_the_last_session_time_per_session() {
        // A session may write session_time repeatedly; the final value is its time.
        let store = store_with(&[vec![
            set("cmi.core.session_time", "00:01:00", "0"),
            set("cmi.core.session_time", "00:10:00", "0"),
        ]]);
        let t = total_time(store.events()).unwrap();
        assert_eq!(t.value, "00:10:00");
        assert_eq!(t.sessions, 1);
    }

    #[test]
    fn total_time_sums_2004_iso8601_with_days() {
        let store = store_with(&[
            vec![set("cmi.session_time", "PT1H30M", "0")],
            vec![set("cmi.session_time", "P1DT2H", "0")], // 26h
        ]);
        let t = total_time(store.events()).unwrap();
        assert_eq!(t.element, "cmi.total_time");
        assert_eq!(t.value, "PT27H30M"); // 1h30m + 26h
    }

    #[test]
    fn total_time_formats_2004_seconds_and_zero() {
        let one = store_with(&[vec![set("cmi.session_time", "PT45.5S", "0")]]);
        assert_eq!(total_time(one.events()).unwrap().value, "PT45.5S");
        let zero = store_with(&[vec![set("cmi.session_time", "PT0S", "0")]]);
        assert_eq!(total_time(zero.events()).unwrap().value, "PT0S");
    }

    #[test]
    fn total_time_is_none_without_session_time() {
        let store = store_with(&[vec![set("cmi.core.lesson_status", "completed", "0")]]);
        assert!(total_time(store.events()).is_none());
    }

    #[test]
    fn total_time_refuses_non_fixed_durations_rather_than_lie() {
        // ISO-8601 years have no fixed second count; report no total, not a wrong one.
        let store = store_with(&[
            vec![set("cmi.session_time", "PT10M", "0")],
            vec![set("cmi.session_time", "P1Y", "0")],
        ]);
        assert!(total_time(store.events()).is_none());
    }

    #[test]
    fn total_time_ignores_rejected_session_time_writes() {
        // A rejected write (bad format) isn't data; only accepted ones count.
        let store = store_with(&[vec![
            set("cmi.core.session_time", "10:00", "405"), // rejected
            set("cmi.core.session_time", "00:10:00", "0"), // accepted
        ]]);
        assert_eq!(total_time(store.events()).unwrap().value, "00:10:00");
    }

    #[test]
    fn total_time_refuses_a_non_representable_sum() {
        // An absurd duration scorm-again somehow accepted — report no total rather
        // than a saturated/garbage value (no crash, no UB; the cast saturates).
        let store = store_with(&[vec![set(
            "cmi.core.session_time",
            "999999999999999999999:00:00",
            "0",
        )]]);
        assert!(total_time(store.events()).is_none());
    }

    #[test]
    fn total_time_resets_with_the_attempt() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![set("cmi.core.session_time", "00:10:00", "0")]);
        store.record_reset();
        assert!(total_time(store.events()).is_none()); // fresh attempt, nothing yet
        store.start_session();
        store.record_scorm(vec![set("cmi.core.session_time", "00:03:00", "0")]);
        assert_eq!(total_time(store.events()).unwrap().value, "00:03:00");
    }
}
