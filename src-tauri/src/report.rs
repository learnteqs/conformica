//! Report export: a versioned, self-describing JSON document (FR-REP-01) derived
//! from the session store and the conformance engine, plus (later) a single-file
//! offline HTML report (FR-REP-02).
//!
//! Design (see the Sprint-7 design synthesis): a thin **envelope + named sections**
//! that re-serializes the types Rust already owns — `Finding`, `Coverage`,
//! `SessionEvent`, `Format`, `RuleMeta`, `VerdictTier` — VERBATIM, never through a
//! shadow DTO (the main way reports start to lie; FR-VAL-07). The only new
//! serialized types are the wrapper structs below. Findings are grouped by their
//! three real provenance sources — `findings.static.{ingest,manifest}` and
//! `findings.runtime` — so the report runs the IDENTICAL `runtime::check` call the
//! live engine makes (no per-session re-derivation that could drift), and a third
//! party can recompute the verdict from `findings` alone (see [`VerdictRef`]).
//!
//! `build_report` is a pure function (the one non-deterministic field,
//! `generated_at`, is injected) so the whole document is byte-reproducible and
//! unit-testable without the Tauri app.

use serde::{Deserialize, Serialize};

use crate::coverage::{self, Coverage};
use crate::findings::Finding;
use crate::ingest::Format;
use crate::rules::{self, RuleMeta, VerdictTier};
use crate::runtime;
use crate::session::{current_attempt, EventKind, SessionEvent, Transport};
use crate::LoadResult;

/// The document SHAPE contract (FR-REP-01). Bumps only when a section/field is
/// added, removed, or retyped — NOT when a rule is added (that changes findings
/// content, tracked by `tool.ruleset_version`). The published JSON Schema validates
/// against this.
pub const SCHEMA_VERSION: u32 = 1;

/// Self-identifying discriminator so a loose JSON blob is recognizable as a report.
const KIND: &str = "conformica.report";

/// The mandatory simulated-learner disclosure (FR-REP-03) — present whenever the
/// report is, since learner-identity values can appear in embedded logs/dumps.
const IDENTITY_NOTE: &str =
    "Learner-identity values shown in any embedded event log or CMI dump are \
simulated by Conformica, not a real learner.";

/// The self-describing conformance report (FR-REP-01).
#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub kind: &'static str,
    pub tool: Tool,
    /// The one non-deterministic field — RFC3339 UTC, injected by the caller.
    pub generated_at: String,
    pub mode: ReportMode,
    pub package: PackageMeta,
    pub scope: ReportScope,
    pub ruleset: RuleSet,
    pub findings: FindingSet,
    pub sessions: Vec<SessionReport>,
    pub coverage: Coverage,
    pub verdict: VerdictRef,
}

/// Provenance of the report (FR-CNF-05): the binary version and the rule-corpus
/// version, which move independently.
#[derive(Debug, Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub version: &'static str,
    pub ruleset_version: &'static str,
}

/// Whether a runtime session is in scope. Derived from the selection, not free input.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ReportMode {
    /// A runtime attempt is included.
    Session,
    /// No session in scope — static findings only.
    StaticOnly,
}

/// Package identity (mirrors `LoadResult`, minus its findings, which live in
/// `findings.static.ingest`).
#[derive(Debug, Serialize)]
pub struct PackageMeta {
    pub name: String,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// What this report chose to include (FR-REP-03), echoed so the selection is
/// checkable from the document itself.
#[derive(Debug, Serialize)]
pub struct ReportScope {
    pub sessions: SessionScope,
    pub include_event_logs: bool,
    pub include_cmi_dump: bool,
    pub note: &'static str,
}

/// The enumerable rule catalog (FR-CNF-01): every rule that COULD fire, with
/// citations — a superset of the rules that did. Each finding's `rule_id` joins here.
#[derive(Debug, Serialize)]
pub struct RuleSet {
    pub rules: &'static [RuleMeta],
}

/// Findings grouped by their three provenance sources. Each array is `Vec<Finding>`
/// serialized verbatim; the union of all three is what the overall verdict folds.
#[derive(Debug, Serialize)]
pub struct FindingSet {
    #[serde(rename = "static")]
    pub static_findings: StaticFindings,
    /// `runtime::check` output over the in-scope attempt (RT-*). Empty in static-only mode.
    pub runtime: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub struct StaticFindings {
    /// Ingestion findings (ING-*) — from the load.
    pub ingest: Vec<Finding>,
    /// Manifest validation findings (VAL-*).
    pub manifest: Vec<Finding>,
}

/// Per-session metadata for an included session (FR-SES-03), with an optional full
/// event-log appendix (FR-REP-03).
#[derive(Debug, Serialize)]
pub struct SessionReport {
    pub session_id: u64,
    pub transport: Transport,
    pub summary: SessionSummary,
    /// The full event log — present only when `scope.include_event_logs`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<SessionEvent>>,
}

/// Cheap, deterministic derivations from a session's event log.
#[derive(Debug, Serialize)]
pub struct SessionSummary {
    pub call_count: usize,
    pub first_seq: u64,
    pub last_seq: u64,
    pub initialized: bool,
    pub terminated: bool,
    /// A force-kill marker belongs to this session (abnormal termination, LCH-04).
    pub abnormal: bool,
}

/// The computed conclusion — redundant with (and recomputable from) `findings`,
/// kept for human/HTML readers and asserted by CI to never lie.
#[derive(Debug, Serialize)]
pub struct VerdictRef {
    pub tier: VerdictTier,
    /// Which finding groups feed the tier — removes the "does runtime count?"
    /// ambiguity for a third-party recompute.
    pub scope: VerdictScope,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub enum VerdictScope {
    /// ingest ∪ manifest ∪ runtime (a session is in scope).
    #[serde(rename = "package+session")]
    PackageSession,
    /// ingest ∪ manifest only (static-only).
    #[serde(rename = "package")]
    Package,
}

/// FR-REP-03 session selection. `current` is the default.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionScope {
    Current,
    All,
    #[serde(untagged)]
    Ids {
        ids: Vec<u64>,
    },
}

/// The FR-REP-03 selection a caller passes to [`build_report`]. Defaults to the
/// current attempt + static findings, no embedded logs.
#[derive(Debug, Clone, Deserialize)]
pub struct ScopeRequest {
    #[serde(default = "default_scope")]
    pub sessions: SessionScope,
    #[serde(default)]
    pub include_event_logs: bool,
    #[serde(default)]
    pub include_cmi_dump: bool,
}

fn default_scope() -> SessionScope {
    SessionScope::Current
}

impl Default for ScopeRequest {
    fn default() -> Self {
        Self {
            sessions: SessionScope::Current,
            include_event_logs: false,
            include_cmi_dump: false,
        }
    }
}

/// Everything `build_report` needs, cloned out of `AppState` under-lock by the
/// command (the lock is released before the pure build runs, like `get_verdict`).
pub struct ReportInputs {
    pub package: LoadResult,
    pub manifest_findings: Vec<Finding>,
    pub events: Vec<SessionEvent>,
    pub version: &'static str,
    pub mastery: Option<f64>,
    pub request: ScopeRequest,
}

/// Build the report. PURE except for `generated_at`, which is injected so the rest
/// of the document is byte-reproducible (FR-VAL-07). Reuses the exact engine
/// functions the live verdict uses — no conformance logic is reimplemented here.
pub fn build_report(inp: &ReportInputs, generated_at: &str) -> Report {
    let scoped = scoped_events(&inp.events, &inp.request.sessions);

    // findings.runtime: the SAME single call `get_session_findings` makes (which
    // re-scopes to current_attempt + groups by session internally), attributed.
    let runtime = rules::attributed(runtime::check(&scoped, inp.version, inp.mastery));
    let coverage = coverage::compute_coverage(&scoped, inp.version);

    let in_session = scoped.iter().any(|e| e.kind == EventKind::ScormCall);
    let (mode, verdict_scope) = if in_session {
        (ReportMode::Session, VerdictScope::PackageSession)
    } else {
        (ReportMode::StaticOnly, VerdictScope::Package)
    };

    // The overall tier is over the union named by verdict.scope — identical fold to
    // lib.rs `verdict_for`. (`info` never moves the tier; see `rules::verdict_tier`.)
    let mut all: Vec<Finding> = inp.package.findings.clone();
    all.extend(inp.manifest_findings.iter().cloned());
    if matches!(verdict_scope, VerdictScope::PackageSession) {
        all.extend(runtime.iter().cloned());
    }
    let tier = rules::verdict_tier(&all);

    Report {
        schema_version: SCHEMA_VERSION,
        kind: KIND,
        tool: Tool {
            name: "conformica",
            version: env!("CARGO_PKG_VERSION"),
            ruleset_version: rules::RULESET_VERSION,
        },
        generated_at: generated_at.to_string(),
        mode,
        package: PackageMeta {
            name: inp.package.name.clone(),
            sha256: inp.package.sha256.clone(),
            format: inp.package.format.clone(),
            label: inp.package.label.clone(),
        },
        scope: ReportScope {
            sessions: inp.request.sessions.clone(),
            include_event_logs: inp.request.include_event_logs,
            include_cmi_dump: inp.request.include_cmi_dump,
            note: IDENTITY_NOTE,
        },
        ruleset: RuleSet {
            rules: rules::rules(),
        },
        findings: FindingSet {
            static_findings: StaticFindings {
                ingest: inp.package.findings.clone(),
                manifest: inp.manifest_findings.clone(),
            },
            runtime,
        },
        sessions: session_reports(&scoped, inp.request.include_event_logs),
        coverage,
        verdict: VerdictRef {
            tier,
            scope: verdict_scope,
        },
    }
}

/// The events selected by the scope. `runtime::check`/`compute_coverage` re-scope
/// to the current attempt internally, so for the default `Current` this equals the
/// whole-log result; `All`/`Ids` are the FR-REP-03 / FR-SES-04 hooks.
fn scoped_events(events: &[SessionEvent], scope: &SessionScope) -> Vec<SessionEvent> {
    match scope {
        SessionScope::Current => current_attempt(events).to_vec(),
        SessionScope::All => events.to_vec(),
        SessionScope::Ids { ids } => events
            .iter()
            .filter(|e| ids.contains(&e.session_id))
            .cloned()
            .collect(),
    }
}

/// Per-session metadata for the in-scope sessions, ordered by `session_id`, with
/// the full log attached only when requested.
fn session_reports(events: &[SessionEvent], include_logs: bool) -> Vec<SessionReport> {
    let mut ids: Vec<u64> = events.iter().map(|e| e.session_id).collect();
    ids.sort_unstable();
    ids.dedup();

    ids.into_iter()
        .map(|id| {
            let session: Vec<&SessionEvent> =
                events.iter().filter(|e| e.session_id == id).collect();
            let transport = session
                .first()
                .map(|e| e.transport)
                .unwrap_or(Transport::Scorm);
            SessionReport {
                session_id: id,
                transport,
                summary: summarize(&session),
                events: include_logs.then(|| session.iter().map(|e| (*e).clone()).collect()),
            }
        })
        .collect()
}

fn summarize(session: &[&SessionEvent]) -> SessionSummary {
    let is = |e: &SessionEvent, names: [&str; 2]| {
        e.kind == EventKind::ScormCall && (e.function == names[0] || e.function == names[1])
    };
    SessionSummary {
        call_count: session
            .iter()
            .filter(|e| e.kind == EventKind::ScormCall)
            .count(),
        first_seq: session.iter().map(|e| e.seq).min().unwrap_or(0),
        last_seq: session.iter().map(|e| e.seq).max().unwrap_or(0),
        initialized: session
            .iter()
            .any(|e| is(e, ["LMSInitialize", "Initialize"])),
        terminated: session.iter().any(|e| is(e, ["LMSFinish", "Terminate"])),
        abnormal: session.iter().any(|e| e.kind == EventKind::ForceKill),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::Severity;
    use crate::ingest::{Format, ScormVersion};
    use crate::session::{ScormCall, SessionStore};
    use std::path::PathBuf;

    const PINNED: &str = "1970-01-01T00:00:00Z";

    fn set(element: &str, value: &str, error: &str) -> ScormCall {
        ScormCall {
            function: "LMSSetValue".to_string(),
            args: vec![element.to_string(), value.to_string()],
            return_value: Some(if error == "0" { "true" } else { "false" }.to_string()),
            error_code: Some(error.to_string()),
            timestamp_ms: 0,
        }
    }
    fn plain(function: &str) -> ScormCall {
        ScormCall {
            function: function.to_string(),
            args: vec![String::new()],
            return_value: Some("true".to_string()),
            error_code: Some("0".to_string()),
            timestamp_ms: 0,
        }
    }

    /// A clean 2004 session that conforms: no static findings, no runtime findings.
    fn clean_inputs() -> ReportInputs {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            plain("Initialize"),
            set("cmi.completion_status", "completed", "0"),
            plain("Terminate"),
        ]);
        ReportInputs {
            package: LoadResult {
                name: "clean.zip".to_string(),
                sha256: "0000000000000000000000000000000000000000000000000000000000000000"
                    .to_string(),
                format: Some(Format::Scorm {
                    version: ScormVersion::V2004 {
                        edition: Some("4th Edition".to_string()),
                    },
                }),
                label: Some("SCORM 2004 4th Edition".to_string()),
                findings: Vec::new(),
            },
            manifest_findings: Vec::new(),
            events: store.events().to_vec(),
            version: "2004",
            mastery: None,
            request: ScopeRequest::default(),
        }
    }

    /// A package that exercises all three finding groups and all severities, with the
    /// event-log appendix on: an ingest warning, a manifest info, and a runtime error
    /// (a rejected status write while initialized → RT-STATUS-VOCAB) → non-conformant.
    fn rich_inputs() -> ReportInputs {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            plain("LMSInitialize"),
            set("cmi.core.lesson_status", "bogus", "405"),
            plain("LMSFinish"),
        ]);
        let ingest = crate::rules::attributed(vec![crate::findings::Finding::new(
            crate::ingest::RULE_FORMAT_UNSUPPORTED,
            Severity::Warning,
            "recognized format not yet supported",
        )]);
        let manifest = crate::rules::attributed(vec![crate::findings::Finding::new(
            crate::manifest::RULE_UNREFERENCED_FILE,
            Severity::Info,
            "file present but not referenced",
        )]);
        ReportInputs {
            package: LoadResult {
                name: "rich.zip".to_string(),
                sha256: "abc123".to_string(),
                format: Some(Format::Scorm {
                    version: ScormVersion::V12,
                }),
                label: Some("SCORM 1.2".to_string()),
                findings: ingest,
            },
            manifest_findings: manifest,
            events: store.events().to_vec(),
            version: "12",
            mastery: None,
            request: ScopeRequest {
                sessions: SessionScope::Current,
                include_event_logs: true,
                include_cmi_dump: false,
            },
        }
    }

    fn fixtures_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/reports")
    }

    type Fixture = (&'static str, fn() -> ReportInputs);
    const FIXTURES: &[Fixture] = &[("clean", clean_inputs), ("rich", rich_inputs)];

    #[test]
    fn reports_match_their_golden() {
        for (name, build) in FIXTURES {
            let report = build_report(&build(), PINNED);
            let actual = serde_json::to_string_pretty(&report).expect("serialize");
            let path = fixtures_dir().join(format!("{name}.report.json"));
            if std::env::var_os("CONFORMICA_BLESS").is_some() {
                std::fs::write(&path, format!("{actual}\n")).expect("write golden");
                continue;
            }
            let golden = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
                .replace("\r\n", "\n");
            assert_eq!(
                actual,
                golden.trim_end_matches('\n'),
                "{name}.report.json drifted (re-bless with CONFORMICA_BLESS=1)"
            );
        }
    }

    #[test]
    fn report_is_byte_identical_across_runs() {
        for (_, build) in FIXTURES {
            let a = serde_json::to_string(&build_report(&build(), PINNED)).unwrap();
            let b = serde_json::to_string(&build_report(&build(), PINNED)).unwrap();
            assert_eq!(a, b);
        }
    }

    /// FR-REP-01 acceptance: a third party recomputes the verdict from the report's
    /// findings ALONE — here, from the serialized bytes, not the in-memory Report.
    #[test]
    fn verdict_is_recomputable_from_findings_alone() {
        for (name, build) in FIXTURES {
            let report = build_report(&build(), PINNED);
            let json = serde_json::to_string(&report).unwrap();
            let v: serde_json::Value = serde_json::from_str(&json).unwrap();

            // The published recompute algorithm: union the finding groups named by
            // verdict.scope, then any error → non-conformant; else any warning →
            // conformant-with-warnings; else conformant.
            let scope = v["verdict"]["scope"].as_str().unwrap();
            let take = |p: &serde_json::Value| -> Vec<Finding> {
                serde_json::from_value(p.clone()).unwrap()
            };
            let mut union = take(&v["findings"]["static"]["ingest"]);
            union.extend(take(&v["findings"]["static"]["manifest"]));
            if scope == "package+session" {
                union.extend(take(&v["findings"]["runtime"]));
            }
            let recomputed = serde_json::to_value(rules::verdict_tier(&union)).unwrap();
            assert_eq!(
                recomputed, v["verdict"]["tier"],
                "{name}: recomputed verdict disagrees with the report's claim"
            );
        }
    }

    /// FR-REP-01 acceptance: exports validate against the published schema (CI).
    #[test]
    fn reports_validate_against_the_published_schema() {
        let schema_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../schemas/conformica-report.v1.schema.json");
        let schema: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&schema_path).unwrap()).unwrap();
        let validator = jsonschema::validator_for(&schema).expect("schema compiles");
        for (name, build) in FIXTURES {
            let instance = serde_json::to_value(build_report(&build(), PINNED)).unwrap();
            let errors: Vec<String> = validator
                .iter_errors(&instance)
                .map(|e| format!("  {e}"))
                .collect();
            assert!(
                errors.is_empty(),
                "{name} failed schema validation:\n{}",
                errors.join("\n")
            );
        }
    }

    #[test]
    fn clean_report_is_conformant_rich_is_not() {
        let clean = build_report(&clean_inputs(), PINNED);
        assert_eq!(clean.verdict.tier, VerdictTier::Conformant);
        assert_eq!(clean.mode, ReportMode::Session);
        assert!(clean.findings.runtime.is_empty());

        let rich = build_report(&rich_inputs(), PINNED);
        assert_eq!(rich.verdict.tier, VerdictTier::NonConformant);
        // All three groups populated; the event log appendix is present.
        assert_eq!(rich.findings.static_findings.ingest.len(), 1);
        assert_eq!(rich.findings.static_findings.manifest.len(), 1);
        assert!(!rich.findings.runtime.is_empty());
        assert!(rich.sessions[0].events.is_some());
    }
}
