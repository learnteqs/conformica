//! Report export: a versioned, self-describing JSON document (FR-REP-01) derived
//! from the session store and the conformance engine, plus (later) a single-file
//! offline HTML report (FR-REP-02).
//!
//! Design: a thin **envelope + named sections** that re-serializes the types
//! Rust already owns — `Finding`, `Coverage`,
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

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::cmi::{self, CmiElement};
use crate::coverage::{self, Coverage};
use crate::findings::{Finding, Severity};
use crate::ingest::Format;
use crate::rules::{self, RuleMeta, VerdictTier};
use crate::runtime;
use crate::session::{current_attempt, launched, EventKind, SessionEvent, Transport};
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
    /// The CMI data model (the FR-UI-03 projection) over this report's scoped events,
    /// present only when `scope.include_cmi_dump` — one entry per element with its
    /// current value, content-side permission, and write history. Scoped like every
    /// other section (so it never shows an out-of-scope attempt); for the default
    /// `Current` scope it equals the live data browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cmi_dump: Option<Vec<CmiElement>>,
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
    /// Runtime findings (RT-*) over the in-scope sessions — `scoped_runtime`. Empty
    /// in static-only mode.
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
    /// Whether the package declares IMS Simple Sequencing (FR-S20-08 notice).
    pub declares_sequencing: bool,
    pub request: ScopeRequest,
}

/// Build the report. PURE except for `generated_at`, which is injected so the rest
/// of the document is byte-reproducible (FR-VAL-07). Reuses the exact engine
/// functions the live verdict uses — no conformance logic is reimplemented here.
pub fn build_report(inp: &ReportInputs, generated_at: &str) -> Report {
    let scoped = scoped_events(&inp.events, &inp.request.sessions);

    // findings.runtime: the SAME engine the live verdict uses, over the chosen scope
    // (FR-VAL-07 — no rule re-derived). `Current` is `check(current_attempt)`, exactly
    // the live `get_session_findings` call; `All`/`Ids` use the per-attempt
    // `per_session` pass filtered to the selected sessions, so cross-attempt
    // never-terminated semantics stay honest and the report can never claim more than
    // it evaluated (the SES-04 hazard this resolves).
    let runtime = rules::attributed(scoped_runtime(
        &inp.events,
        &inp.request.sessions,
        inp.version,
        inp.mastery,
    ));
    // A package that isn't a supported SCORM package (cmi5/xAPI/AICC, or unrecognized)
    // was never evaluated — honest "not evaluated" coverage, not SCORM-framed coverage
    // that didn't run (the verdict folds the format finding to Indeterminate; matches
    // the live `get_verdict`). Prime Directive 1.
    let mut coverage = if inp.package.format.as_ref().is_some_and(Format::supported) {
        coverage::compute_coverage(&scoped, inp.version)
    } else {
        coverage::not_evaluated(inp.package.label.as_deref())
    };
    if inp.declares_sequencing {
        coverage::note_sequencing(&mut coverage); // FR-S20-08
    }

    // A launch counts even if the lesson made no call: that finding has to reach the
    // verdict. A truncation marker counts as "a session was attempted" — otherwise a
    // package whose in-scope attempt captured nothing (because the budget was
    // exhausted earlier) would be StaticOnly, and the runtime truncation finding
    // would never reach the verdict (it would read clean — Prime Directive 1).
    let in_session =
        launched(&scoped) || scoped.iter().any(|e| e.kind == EventKind::CaptureTruncated);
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
    let tier = rules::verdict_tier(&all, in_session);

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
        // FR-REP-03: the CMI dump is projected from the report's SCOPED events — the
        // same selection every other section uses — so it can never show an attempt the
        // report's scope excludes (Prime Directive 1; the scope-leak the appendix guards
        // against). `project` scopes to the current attempt WITHIN that selection, so a
        // reset's cleared model is honestly empty and attempts never merge across it. For
        // the default `Current` scope this equals the live browser (`get_cmi_model`).
        cmi_dump: inp
            .request
            .include_cmi_dump
            .then(|| cmi::project(&scoped, inp.version)),
        coverage,
        verdict: VerdictRef {
            tier,
            scope: verdict_scope,
        },
    }
}

/// The events selected by the scope, for coverage, the session appendix, and the
/// `mode`/`verdict_scope` decision. `scoped_runtime` evaluates the matching runtime
/// findings (SES-04): for `Current` both are the current attempt; for `All`/`Ids`
/// both span the selected sessions, evaluated per attempt — so the report's verdict,
/// coverage, and appendix all agree and none claims more than was evaluated.
fn scoped_events(events: &[SessionEvent], scope: &SessionScope) -> Vec<SessionEvent> {
    let mut scoped = match scope {
        SessionScope::Current => current_attempt(events).to_vec(),
        SessionScope::All => events.to_vec(),
        SessionScope::Ids { ids } => events
            .iter()
            .filter(|e| ids.contains(&e.session_id))
            .cloned()
            .collect(),
    };
    // Capture truncation is a PACKAGE-wide failure (the budget is shared), so a
    // scoped report must still reflect it even when the marker falls outside the
    // chosen scope — otherwise a scope excluding it could read clean over data we
    // dropped (Prime Directive 1). Carry any truncation marker into every scope.
    if !scoped.iter().any(|e| e.kind == EventKind::CaptureTruncated) {
        if let Some(marker) = events
            .iter()
            .find(|e| e.kind == EventKind::CaptureTruncated)
        {
            scoped.push(marker.clone());
        }
    }
    scoped
}

/// Runtime findings for the chosen scope, by the SAME engine the live verdict uses
/// (FR-VAL-07). `Current` is `check(current_attempt)` — exactly the live
/// `get_session_findings`. `All`/`Ids` use the per-attempt `per_session` pass
/// (preserving cross-attempt never-terminated semantics) filtered to the selected
/// sessions. Capture truncation is package-wide: a single truncation finding is
/// present for any truncated package, whatever the scope (Prime Directive 1).
fn scoped_runtime(
    events: &[SessionEvent],
    scope: &SessionScope,
    version: &str,
    mastery: Option<f64>,
) -> Vec<Finding> {
    let truncated = events.iter().any(|e| e.kind == EventKind::CaptureTruncated);
    match scope {
        // `check` emits the truncation finding itself when the flag is set.
        SessionScope::Current => {
            runtime::check(current_attempt(events), version, mastery, truncated)
        }
        _ => {
            let in_scope = scope_session_ids(events, scope);
            let mut out: Vec<Finding> = runtime::per_session(events, version, mastery)
                .into_iter()
                .filter(|(id, _)| in_scope.contains(id))
                .flat_map(|(_, findings)| findings)
                // Judged over the whole scope, as in a single attempt: a lesson counts as
                // tested if any of its sessions here opened one.
                .filter(|f| f.rule_id != runtime::RULE_NO_SESSION)
                .collect();
            if truncated {
                out.push(runtime::capture_truncated_finding());
            } else {
                let in_scope = scoped_events(events, scope);
                out.extend(runtime::check_untested(&in_scope));
            }
            out
        }
    }
}

/// The session ids a scope selects — for filtering `per_session` to the report's
/// chosen sessions.
fn scope_session_ids(events: &[SessionEvent], scope: &SessionScope) -> BTreeSet<u64> {
    match scope {
        SessionScope::Current => current_attempt(events)
            .iter()
            .map(|e| e.session_id)
            .collect(),
        SessionScope::All => events.iter().map(|e| e.session_id).collect(),
        SessionScope::Ids { ids } => ids.iter().copied().collect(),
    }
}

/// Per-session metadata for the in-scope sessions, ordered by `session_id`, with
/// the full log attached only when requested.
fn session_reports(events: &[SessionEvent], include_logs: bool) -> Vec<SessionReport> {
    // Exclude the package-wide CaptureTruncated marker from the appendix's session
    // set: `scoped_events` carries it into every scope so the verdict can't launder
    // truncation, but it keeps its ORIGINAL session_id — which may be outside the
    // selected scope. Listing it would make the appendix claim a session the scope
    // didn't select and that runtime/coverage never evaluated (a scope-claim lie;
    // Prime Directive 1 — the report.rs:300 hazard via the appendix surface). The
    // truncation still reaches the verdict via `in_session` + the runtime truncation
    // finding, which read the marker directly.
    let mut ids: Vec<u64> = events
        .iter()
        .filter(|e| e.kind != EventKind::CaptureTruncated)
        .map(|e| e.session_id)
        .collect();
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

/// Summarize a single session's events (SES-04 history). Public so the
/// session-history IPC reuses the exact summary the report embeds — one definition,
/// no drift.
pub fn summarize_session(events: &[SessionEvent], session_id: u64) -> SessionSummary {
    let session: Vec<&SessionEvent> = events
        .iter()
        .filter(|e| e.session_id == session_id)
        .collect();
    summarize(&session)
}

fn summarize(session: &[&SessionEvent]) -> SessionSummary {
    let is = |e: &SessionEvent, names: [&str; 2]| {
        // One that the LMS refused opened or ended nothing.
        e.kind == EventKind::ScormCall
            && (e.function == names[0] || e.function == names[1])
            && e.return_value.as_deref() != Some("false")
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

// ── HTML report (FR-REP-02) ──────────────────────────────────────────────────
// A single-file, self-contained, offline, no-JS render of the SAME `Report` value
// (so JSON and HTML cannot drift; FR-VAL-07). All interpolated text is
// HTML-escaped — package names, manifest content, and finding messages are
// untrusted, and an injected `<script>` must never become live markup.

/// Render the report as one self-contained HTML document: inline CSS, no scripts,
/// no external resource references (FR-REP-02). Pure over `report`.
pub fn render_html(report: &Report) -> String {
    let mut h = String::new();
    h.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    h.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    h.push_str(&format!(
        "<title>Conformica report — {}</title>\n",
        esc(&report.package.name)
    ));
    h.push_str("<style>\n");
    h.push_str(REPORT_CSS);
    h.push_str("</style>\n</head>\n<body>\n<main>\n");

    // Header: package identity + provenance.
    h.push_str(
        "<header class=\"head\">\n<h1>Conformica conformance report</h1>\n<dl class=\"meta\">\n",
    );
    meta_row(&mut h, "Package", &report.package.name);
    if let Some(label) = &report.package.label {
        meta_row(&mut h, "Format", label);
    }
    meta_row(&mut h, "SHA-256", &report.package.sha256);
    meta_row(
        &mut h,
        "Tool",
        &format!(
            "{} {} · ruleset {}",
            report.tool.name, report.tool.version, report.tool.ruleset_version
        ),
    );
    meta_row(&mut h, "Generated", &report.generated_at);
    h.push_str("</dl>\n</header>\n");

    // Verdict banner.
    let (tier_label, tier_class) = tier_display(&report.verdict.tier);
    h.push_str(&format!(
        "<section class=\"verdict verdict--{tier_class}\">\n<span class=\"verdict__tier\">{tier_label}</span>\n\
         <span class=\"verdict__counts\">{}</span>\n</section>\n",
        esc(&finding_summary(report)),
    ));

    // Findings, grouped exactly as the JSON.
    findings_table(
        &mut h,
        "Package — ingestion",
        &report.findings.static_findings.ingest,
    );
    findings_table(
        &mut h,
        "Package — manifest",
        &report.findings.static_findings.manifest,
    );
    findings_table(&mut h, "Runtime", &report.findings.runtime);

    // Coverage.
    h.push_str("<section class=\"cov\">\n<h2>Coverage</h2>\n<dl class=\"meta\">\n");
    meta_row(
        &mut h,
        "Areas run",
        &join_or(&report.coverage.areas_run, "—"),
    );
    meta_row(
        &mut h,
        "Data model exercised",
        &join_or(&report.coverage.groups_exercised, "none"),
    );
    meta_row(
        &mut h,
        "Not exercised",
        &join_or(&report.coverage.groups_untested, "—"),
    );
    meta_row(
        &mut h,
        "Sessions",
        &report.coverage.session_count.to_string(),
    );
    h.push_str("</dl>\n");
    if !report.coverage.notices.is_empty() {
        h.push_str("<ul class=\"notices\">\n");
        for n in &report.coverage.notices {
            h.push_str(&format!("<li>{}</li>\n", esc(n)));
        }
        h.push_str("</ul>\n");
    }
    h.push_str("</section>\n");

    // Session summaries + optional event-log appendix.
    if !report.sessions.is_empty() {
        h.push_str("<section class=\"sessions\">\n<h2>Sessions</h2>\n");
        for s in &report.sessions {
            let term = if s.summary.abnormal {
                "abnormal"
            } else if s.summary.terminated {
                "terminated"
            } else if s.summary.initialized {
                "not terminated"
            } else {
                "not initialized"
            };
            h.push_str(&format!(
                "<div class=\"session\">\n<h3>Session {} <small>({})</small></h3>\n\
                 <p class=\"session__meta\">{} calls · seq {}–{} · {}</p>\n",
                s.session_id,
                esc(format!("{:?}", s.transport).to_lowercase().as_str()),
                s.summary.call_count,
                s.summary.first_seq,
                s.summary.last_seq,
                term,
            ));
            if let Some(events) = &s.events {
                event_log(&mut h, events);
            }
            h.push_str("</div>\n");
        }
        h.push_str("</section>\n");
    }

    // Optional CMI data-model dump (FR-REP-03), present only when requested.
    if let Some(dump) = &report.cmi_dump {
        cmi_dump_section(&mut h, dump);
    }

    // Mandatory simulated-learner disclosure.
    h.push_str(&format!(
        "<footer class=\"note\">\n<p>{}</p>\n",
        esc(report.scope.note)
    ));
    h.push_str(&format!(
        "<p class=\"fine\">schema {} · {}</p>\n</footer>\n",
        report.schema_version, report.kind
    ));
    h.push_str("</main>\n</body>\n</html>\n");
    h
}

fn meta_row(h: &mut String, key: &str, value: &str) {
    h.push_str(&format!("<dt>{}</dt><dd>{}</dd>\n", esc(key), esc(value)));
}

fn finding_summary(report: &Report) -> String {
    let all = report
        .findings
        .static_findings
        .ingest
        .iter()
        .chain(&report.findings.static_findings.manifest)
        .chain(&report.findings.runtime);
    let (mut e, mut w, mut i) = (0u32, 0u32, 0u32);
    for f in all {
        match f.severity {
            Severity::Error => e += 1,
            Severity::Warning => w += 1,
            Severity::Info => i += 1,
        }
    }
    let mut parts = Vec::new();
    if e > 0 {
        parts.push(format!("{e} error{}", plural(e)));
    }
    if w > 0 {
        parts.push(format!("{w} warning{}", plural(w)));
    }
    if i > 0 {
        parts.push(format!("{i} info"));
    }
    if parts.is_empty() {
        "no findings".to_string()
    } else {
        parts.join(", ")
    }
}

fn plural(n: u32) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn findings_table(h: &mut String, title: &str, findings: &[Finding]) {
    h.push_str(&format!(
        "<section class=\"findings\">\n<h2>{}</h2>\n",
        esc(title)
    ));
    if findings.is_empty() {
        h.push_str("<p class=\"clean\">No findings.</p>\n</section>\n");
        return;
    }
    h.push_str("<table>\n<thead><tr><th>Severity</th><th>Rule</th><th>Message</th><th>Citation</th><th>Where</th></tr></thead>\n<tbody>\n");
    for f in findings {
        let (sev_label, sev_class) = severity_display(f.severity);
        let where_ = if let Some(seq) = f.event_seq {
            format!("call #{seq}")
        } else if let Some(loc) = &f.location {
            match loc.line {
                Some(line) => format!("{}:{line}", loc.file),
                None => loc.file.clone(),
            }
        } else if let Some(node) = &f.node {
            node.clone()
        } else {
            String::new()
        };
        h.push_str(&format!(
            "<tr class=\"sev--{sev_class}\"><td><span class=\"pill pill--{sev_class}\">{sev_label}</span></td>\
             <td class=\"mono\">{}</td><td>{}</td><td class=\"cite\">{}</td><td class=\"mono\">{}</td></tr>\n",
            esc(&f.rule_id),
            esc(&f.message),
            esc(f.citation.as_deref().unwrap_or("")),
            esc(&where_),
        ));
    }
    h.push_str("</tbody>\n</table>\n</section>\n");
}

fn cmi_dump_section(h: &mut String, dump: &[CmiElement]) {
    h.push_str(
        "<section class=\"cmi\">\n<h2>CMI data model</h2>\n<table>\n\
         <thead><tr><th>element</th><th>value</th><th>perm</th><th>writes</th></tr></thead>\n<tbody>\n",
    );
    for el in dump {
        h.push_str(&format!(
            "<tr><td class=\"mono\">{}</td><td class=\"mono\">{}</td>\
             <td class=\"mono\">{}</td><td class=\"mono\">{}</td></tr>\n",
            esc(&el.element),
            esc(&el.value),
            esc(el.permission),
            el.writes.len(),
        ));
    }
    h.push_str("</tbody>\n</table>\n</section>\n");
}

fn event_log(h: &mut String, events: &[SessionEvent]) {
    h.push_str("<details class=\"log\">\n<summary>Event log</summary>\n<table>\n\
        <thead><tr><th>seq</th><th>function</th><th>args</th><th>→</th><th>err</th></tr></thead>\n<tbody>\n");
    for e in events {
        let err = e.error_code.as_deref().unwrap_or("");
        let bad = !err.is_empty() && err != "0";
        h.push_str(&format!(
            "<tr{}><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td>\
             <td class=\"mono\">{}</td><td class=\"mono\">{}</td></tr>\n",
            if bad { " class=\"sev--error\"" } else { "" },
            e.seq,
            esc(&e.function),
            esc(&e.args.join(", ")),
            esc(e.return_value.as_deref().unwrap_or("")),
            esc(err),
        ));
    }
    h.push_str("</tbody>\n</table>\n</details>\n");
}

fn join_or(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        empty.to_string()
    } else {
        items.join(", ")
    }
}

fn tier_display(tier: &VerdictTier) -> (&'static str, &'static str) {
    match tier {
        VerdictTier::NonConformant => ("Non-conformant", "error"),
        VerdictTier::Indeterminate => ("Indeterminate — not certified", "indeterminate"),
        VerdictTier::NotTested => ("Not tested", "indeterminate"),
        VerdictTier::ConformantWithWarnings => ("Conformant with warnings", "warning"),
        VerdictTier::Conformant => ("Conformant", "ok"),
    }
}

fn severity_display(severity: Severity) -> (&'static str, &'static str) {
    match severity {
        Severity::Error => ("error", "error"),
        Severity::Warning => ("warning", "warning"),
        Severity::Info => ("info", "info"),
    }
}

/// Escape text for HTML so untrusted content (package names, finding messages,
/// manifest data) can never inject markup.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

const REPORT_CSS: &str = "\
*{box-sizing:border-box}\
body{margin:0;background:#f4f4f6;color:#1c1c20;font:15px/1.5 system-ui,-apple-system,Segoe UI,Roboto,sans-serif}\
main{max-width:62rem;margin:0 auto;padding:1.5rem}\
h1{font-size:1.4rem;margin:0 0 .75rem}h2{font-size:1rem;text-transform:uppercase;letter-spacing:.05em;color:#55555f;margin:1.5rem 0 .5rem}\
h3{font-size:.95rem;margin:.75rem 0 .25rem}small{color:#77777f;font-weight:400}\
.meta{display:grid;grid-template-columns:auto 1fr;gap:.15rem .75rem;margin:0}\
.meta dt{color:#77777f}.meta dd{margin:0}\
.verdict{display:flex;justify-content:space-between;align-items:baseline;gap:1rem;padding:.75rem 1rem;border-radius:6px;border-left:6px solid #999;margin:1rem 0}\
.verdict__tier{font-size:1.15rem;font-weight:600}.verdict__counts{color:#55555f}\
.verdict--error{background:#fdecec;border-left-color:#d23b3b}\
.verdict--indeterminate{background:#eef0f4;border-left-color:#7a7f8a}\
.verdict--warning{background:#fdf6e3;border-left-color:#d99a2b}\
.verdict--ok{background:#e9f7ee;border-left-color:#2f9e54}\
table{width:100%;border-collapse:collapse;font-size:.86rem}\
th,td{text-align:left;padding:.35rem .5rem;border-bottom:1px solid #e2e2e8;vertical-align:top}\
th{color:#77777f;font-weight:600;font-size:.72rem;text-transform:uppercase;letter-spacing:.04em}\
.mono{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.8rem}\
.cite{color:#77777f;font-size:.78rem}\
.pill{display:inline-block;padding:.05rem .4rem;border-radius:999px;font-size:.7rem;text-transform:uppercase;letter-spacing:.03em}\
.pill--error{background:#d23b3b;color:#fff}.pill--warning{background:#d99a2b;color:#fff}.pill--info{background:#5a7fb0;color:#fff}\
.clean{color:#2f9e54}\
.notices{color:#55555f;font-size:.85rem;margin:.5rem 0 0;padding-left:1.1rem}\
.session{border:1px solid #e2e2e8;border-radius:6px;padding:.5rem .75rem;margin:.5rem 0}\
.session__meta{color:#77777f;font-size:.82rem;margin:0 0 .25rem}\
.log summary{cursor:pointer;color:#55555f;font-size:.82rem}\
.note{margin-top:2rem;padding-top:.75rem;border-top:1px solid #e2e2e8;color:#55555f;font-size:.82rem}\
.fine{color:#9a9aa3;font-size:.72rem}\
";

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
            declares_sequencing: false,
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
        // A genuine SCORM-package ingest warning (hash unreadable) — NOT a format
        // finding, which now drives Indeterminate (this is a supported SCORM package
        // exercising the error path via its runtime finding).
        let ingest = crate::rules::attributed(vec![crate::findings::Finding::new(
            crate::ingest::RULE_HASH_UNREADABLE,
            Severity::Warning,
            "could not hash the package for its identity",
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
            declares_sequencing: false,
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
    const FIXTURES: &[Fixture] = &[
        ("clean", clean_inputs),
        ("rich", rich_inputs),
        ("markers", markers_inputs),
        ("untested", untested_inputs),
    ];

    // APP-04 round-3 regression / Prime Directive 1: a scoped report must NOT
    // launder a package-wide truncation that falls outside the chosen scope. Here
    // a storm truncates in session 1; the report is scoped to the post-reset
    // current attempt (session 2, which captured nothing) — it must still be
    // Indeterminate, not a clean pass over the session we dropped.
    #[test]
    fn scoped_report_does_not_launder_truncation() {
        let mut store = SessionStore::default();
        store.start_session();
        let big = "y".repeat(70_000);
        let mut storm = vec![plain("LMSInitialize")];
        storm.extend((0..600).map(|_| set("cmi.suspend_data", &big, "0")));
        store.record_scorm(storm); // budget exhausted; marker tagged session 1
        store.record_reset();
        store.start_session();
        store.record_scorm(vec![plain("LMSInitialize"), plain("LMSFinish")]); // captures nothing

        let inputs = ReportInputs {
            package: LoadResult {
                name: "p.zip".to_string(),
                sha256: "0".repeat(64),
                format: Some(Format::Scorm {
                    version: ScormVersion::V12,
                }),
                label: Some("SCORM 1.2".to_string()),
                findings: Vec::new(),
            },
            manifest_findings: Vec::new(),
            events: store.events().to_vec(),
            version: "12",
            mastery: None,
            declares_sequencing: false,
            request: ScopeRequest::default(), // Current — excludes the session-1 marker
        };
        let report = build_report(&inputs, PINNED);
        assert_eq!(report.verdict.tier, VerdictTier::Indeterminate);
    }

    // ── SES-04: honest subset export (the report.rs:300 hazard, now resolved) ──

    /// A 2-attempt package: session 1 writes an out-of-vocab status (RT-STATUS-VOCAB,
    /// error) then terminates; reset; session 2 is clean. The basis for proving a
    /// subset scope evaluates exactly the chosen sessions — no more, no less.
    fn two_attempt_inputs(sessions: SessionScope) -> ReportInputs {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            plain("LMSInitialize"),
            set("cmi.core.lesson_status", "bogus", "405"),
            plain("LMSFinish"),
        ]);
        store.record_reset();
        store.start_session();
        store.record_scorm(vec![plain("LMSInitialize"), plain("LMSFinish")]);
        ReportInputs {
            package: LoadResult {
                name: "two.zip".to_string(),
                sha256: "0".repeat(64),
                format: Some(Format::Scorm {
                    version: ScormVersion::V12,
                }),
                label: Some("SCORM 1.2".to_string()),
                findings: Vec::new(),
            },
            manifest_findings: Vec::new(),
            events: store.events().to_vec(),
            version: "12",
            mastery: None,
            declares_sequencing: false,
            request: ScopeRequest {
                sessions,
                include_event_logs: false,
                include_cmi_dump: false,
            },
        }
    }

    /// A package whose appendix carries the lifecycle markers (FR-SES-01/05, UI-06,
    /// LCH-04), not just SCORM calls: session 1 launches (session-start), runs clean,
    /// is reset (reset); session 2 launches (session-start), initializes, and is
    /// force-killed (force-kill — abnormal end). With `include_event_logs` and the
    /// `All` scope, every one of those `kind`s lands in the exported `events` — so this
    /// fixture is the schema guard for the real export shape (the published
    /// `sessionEvent.kind` enum must admit every marker the store can emit, not only
    /// `scorm-call`). `capture-truncated` can't be reached cheaply (a 32 MiB storm),
    /// so the exhaustive `every_event_kind_*` test covers it.
    fn markers_inputs() -> ReportInputs {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_session_start("learner-1".to_string(), "Pat Learner".to_string(), None);
        store.record_scorm(vec![
            plain("LMSInitialize"),
            set("cmi.core.lesson_status", "completed", "0"),
            plain("LMSFinish"),
        ]);
        store.record_reset();
        store.start_session();
        store.record_session_start("learner-2".to_string(), "Sam Learner".to_string(), None);
        store.record_scorm(vec![plain("LMSInitialize")]);
        store.record_force_kill();
        ReportInputs {
            package: LoadResult {
                name: "markers.zip".to_string(),
                sha256: "1".repeat(64),
                format: Some(Format::Scorm {
                    version: ScormVersion::V12,
                }),
                label: Some("SCORM 1.2".to_string()),
                findings: Vec::new(),
            },
            manifest_findings: Vec::new(),
            events: store.events().to_vec(),
            version: "12",
            mastery: None,
            declares_sequencing: false,
            request: ScopeRequest {
                sessions: SessionScope::All,
                include_event_logs: true,
                include_cmi_dump: false,
            },
        }
    }

    fn session_ids(report: &Report) -> Vec<u64> {
        report.sessions.iter().map(|s| s.session_id).collect()
    }

    /// A two-lesson course: lesson `a` runs clean in session 1, lesson `b` makes no call in
    /// session 2.
    fn untested_inputs() -> ReportInputs {
        let mut store = SessionStore::default();
        for (item, calls) in [
            ("a", vec![plain("LMSInitialize"), plain("LMSFinish")]),
            ("b", vec![]),
        ] {
            store.start_session();
            let item = Some((item.to_string(), false));
            store.record_session_start("learner-1".to_string(), "Pat".to_string(), item);
            store.record_scorm(calls);
        }
        ReportInputs {
            events: store.events().to_vec(),
            ..two_attempt_inputs(SessionScope::Current)
        }
    }

    #[test]
    fn a_report_over_an_untested_lesson_is_not_tested() {
        let report = |sessions| {
            let mut inputs = untested_inputs();
            inputs.request.sessions = sessions;
            build_report(&inputs, PINNED)
        };
        let ids = |ids: &[u64]| SessionScope::Ids { ids: ids.to_vec() };
        for scope in [SessionScope::Current, SessionScope::All, ids(&[2])] {
            let report = report(scope);
            assert_eq!(report.verdict.tier, VerdictTier::NotTested);
            assert_eq!(report.verdict.scope, VerdictScope::PackageSession);
            assert_eq!(report.findings.runtime.len(), 1);
            assert!(render_html(&report).contains("Not tested"));
        }
        assert_eq!(report(ids(&[1])).verdict.tier, VerdictTier::Conformant);

        // Only an asset launched: the lessons beside it haven't been tested.
        let mut store = SessionStore::default();
        store.start_session();
        let item = Some(("intro".to_string(), true));
        store.record_session_start("learner-1".to_string(), "Pat".to_string(), item);
        let mut inputs = untested_inputs();
        inputs.events = store.events().to_vec();
        let asset = build_report(&inputs, PINNED);
        assert_eq!(asset.verdict.tier, VerdictTier::NotTested);

        // Nothing launched at all.
        let mut inputs = untested_inputs();
        inputs.events.clear();
        let report = build_report(&inputs, PINNED);
        assert_eq!(report.verdict.tier, VerdictTier::NotTested);
        assert_eq!(report.verdict.scope, VerdictScope::Package);
    }

    #[test]
    fn subset_export_evaluates_only_the_selected_sessions() {
        // Ids{[1]}: session 1's status error is in scope → non-conformant, appendix
        // lists exactly session 1.
        let one = build_report(
            &two_attempt_inputs(SessionScope::Ids { ids: vec![1] }),
            PINNED,
        );
        assert!(one
            .findings
            .runtime
            .iter()
            .any(|f| f.rule_id == crate::runtime::RULE_STATUS_VOCAB));
        assert_eq!(one.verdict.tier, VerdictTier::NonConformant);
        assert_eq!(session_ids(&one), vec![1]);

        // Ids{[2]}: the clean session, with NO leakage of session 1's error.
        let two = build_report(
            &two_attempt_inputs(SessionScope::Ids { ids: vec![2] }),
            PINNED,
        );
        assert!(two.findings.runtime.is_empty());
        assert_eq!(two.verdict.tier, VerdictTier::Conformant);
        assert_eq!(session_ids(&two), vec![2]);
    }

    #[test]
    fn all_scope_spans_attempts_current_does_not() {
        // All: both sessions in scope; session 1's error makes the report non-conformant
        // and coverage counts both sessions.
        let all = build_report(&two_attempt_inputs(SessionScope::All), PINNED);
        assert!(all
            .findings
            .runtime
            .iter()
            .any(|f| f.rule_id == crate::runtime::RULE_STATUS_VOCAB));
        assert_eq!(all.verdict.tier, VerdictTier::NonConformant);
        assert_eq!(all.coverage.session_count, 2);

        // Current (the default): only the clean post-reset attempt — the live verdict.
        let current = build_report(&two_attempt_inputs(SessionScope::Current), PINNED);
        assert!(current.findings.runtime.is_empty());
        assert_eq!(current.verdict.tier, VerdictTier::Conformant);
        assert_eq!(session_ids(&current), vec![2]);
    }

    #[test]
    fn subset_export_still_reflects_package_wide_truncation() {
        // A storm truncates in session 1; a report scoped to ONLY session 2 (which
        // captured nothing) must still be Indeterminate — truncation is package-wide,
        // so no subset can read clean over data we dropped (Prime Directive 1).
        let mut store = SessionStore::default();
        store.start_session();
        let big = "y".repeat(70_000);
        let mut storm = vec![plain("LMSInitialize")];
        storm.extend((0..600).map(|_| set("cmi.suspend_data", &big, "0")));
        store.record_scorm(storm);
        store.record_reset();
        store.start_session();
        store.record_scorm(vec![plain("LMSInitialize"), plain("LMSFinish")]); // captures nothing

        let inputs = ReportInputs {
            package: LoadResult {
                name: "p.zip".to_string(),
                sha256: "0".repeat(64),
                format: Some(Format::Scorm {
                    version: ScormVersion::V12,
                }),
                label: Some("SCORM 1.2".to_string()),
                findings: Vec::new(),
            },
            manifest_findings: Vec::new(),
            events: store.events().to_vec(),
            version: "12",
            mastery: None,
            declares_sequencing: false,
            request: ScopeRequest {
                sessions: SessionScope::Ids { ids: vec![2] },
                include_event_logs: false,
                include_cmi_dump: false,
            },
        };
        let report = build_report(&inputs, PINNED);
        assert_eq!(report.verdict.tier, VerdictTier::Indeterminate);
        // ...and the appendix must NOT list session 1 (the truncated, out-of-scope
        // session). The carried package-wide truncation marker keeps its original
        // session_id; surfacing it here would make report.sessions claim a session
        // the Ids{[2]} scope excluded and runtime/coverage never evaluated — the same
        // scope-claim lie this PR closes, via the appendix surface (caught in the
        // adversarial review of this change).
        assert!(
            !session_ids(&report).contains(&1),
            "appendix leaked the out-of-scope truncated session: {:?}",
            session_ids(&report)
        );
    }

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
            // verdict.scope, then any ING-FORMAT-UNSUPPORTED/UNRECOGNIZED →
            // indeterminate (not evaluated against a supported spec); else any error →
            // non-conformant; else RT-CAPTURE-TRUNCATED → indeterminate; else scope
            // "package" (nothing launched) or RT-NO-SESSION → not-tested; else any
            // warning → conformant-with-warnings; else conformant.
            let scope = v["verdict"]["scope"].as_str().unwrap();
            let take = |p: &serde_json::Value| -> Vec<Finding> {
                serde_json::from_value(p.clone()).unwrap()
            };
            let mut union = take(&v["findings"]["static"]["ingest"]);
            union.extend(take(&v["findings"]["static"]["manifest"]));
            if scope == "package+session" {
                union.extend(take(&v["findings"]["runtime"]));
            }
            // Fold the union with the schema's PROSE algorithm reimplemented here
            // (not the production `verdict_tier`), so the published recompute
            // instructions a third party follows are themselves under test.
            let has = |sev: Severity| union.iter().any(|f| f.severity == sev);
            let indeterminate_post_error = union.iter().any(|f| {
                f.rule_id == crate::runtime::RULE_CAPTURE_TRUNCATED
                    || f.rule_id == crate::manifest::RULE_UNDECLARED_NS_FOREIGN
            });
            let not_evaluated = union.iter().any(|f| {
                f.rule_id == crate::ingest::RULE_FORMAT_UNSUPPORTED
                    || f.rule_id == crate::ingest::RULE_FORMAT_UNRECOGNIZED
            });
            let recomputed = if not_evaluated {
                "indeterminate"
            } else if has(Severity::Error) {
                "non-conformant"
            } else if indeterminate_post_error {
                "indeterminate"
            } else if scope == "package"
                || union
                    .iter()
                    .any(|f| f.rule_id == crate::runtime::RULE_NO_SESSION)
            {
                "not-tested"
            } else if has(Severity::Warning) {
                "conformant-with-warnings"
            } else {
                "conformant"
            };
            assert_eq!(
                serde_json::Value::from(recomputed),
                v["verdict"]["tier"],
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

    /// FR-REP-03: `include_cmi_dump` actually embeds the data model (the flag was
    /// previously threaded through and echoed in `scope` but never built anything — a
    /// report advertising a section it didn't deliver). Off by default; on → the scoped
    /// projection, and the dump-bearing report still validates against the schema.
    #[test]
    fn include_cmi_dump_embeds_the_scoped_data_model() {
        let mut inputs = clean_inputs(); // a clean 2004 attempt with an accepted write
        assert!(build_report(&inputs, PINNED).cmi_dump.is_none());

        inputs.request.include_cmi_dump = true;
        let report = build_report(&inputs, PINNED);
        let dump = report
            .cmi_dump
            .as_ref()
            .expect("dump present when requested");
        let status = dump
            .iter()
            .find(|e| e.element == "cmi.completion_status")
            .expect("the accepted completion_status write is in the dump");
        assert_eq!(status.value, "completed");
        assert_eq!(status.permission, "rw");

        let schema_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../schemas/conformica-report.v1.schema.json");
        let schema: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&schema_path).unwrap()).unwrap();
        let validator = jsonschema::validator_for(&schema).expect("schema compiles");
        let instance = serde_json::to_value(&report).unwrap();
        assert!(
            validator.iter_errors(&instance).next().is_none(),
            "dump-bearing report fails schema validation"
        );

        // The HTML report renders the dump when present (no silent omission)…
        let html = render_html(&report);
        assert!(html.contains("CMI data model"));
        assert!(html.contains("cmi.completion_status"));
        // …and the dump section keeps the offline/no-script invariant (FR-REP-02): a
        // hostile element/value can't smuggle in an external reference or script.
        for needle in [
            "<script", "<link", "<iframe", " src=", " href=", "url(", "@import", "http://",
            "https://",
        ] {
            assert!(
                !html.contains(needle),
                "dump HTML contains an external/script reference: {needle:?}"
            );
        }
    }

    /// Adversarial-review regression (Prime Directive 1): the dump is scoped like every
    /// other section, so it can NEVER show an attempt the report's scope excludes. A
    /// 2-attempt 1.2 package — attempt 1 writes score.raw; reset; attempt 2 (current)
    /// writes lesson_status — previously embedded the current attempt's model in a
    /// report scoped to the past attempt.
    #[test]
    fn cmi_dump_is_scoped_like_the_rest_of_the_report() {
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![set("cmi.core.score.raw", "85", "0")]);
        store.record_reset();
        store.start_session();
        store.record_scorm(vec![set("cmi.core.lesson_status", "completed", "0")]);
        let inputs = |sessions| ReportInputs {
            package: LoadResult {
                name: "two.zip".to_string(),
                sha256: "0".repeat(64),
                format: Some(Format::Scorm {
                    version: ScormVersion::V12,
                }),
                label: Some("SCORM 1.2".to_string()),
                findings: Vec::new(),
            },
            manifest_findings: Vec::new(),
            events: store.events().to_vec(),
            version: "12",
            mastery: None,
            declares_sequencing: false,
            request: ScopeRequest {
                sessions,
                include_event_logs: false,
                include_cmi_dump: true,
            },
        };
        let dump = |s| build_report(&inputs(s), PINNED).cmi_dump.unwrap();
        let has = |d: &[CmiElement], el: &str| d.iter().any(|e| e.element == el);

        // Current (default): the current attempt's model — lesson_status, NOT the
        // pre-reset score.raw (a reset clears the model).
        let cur = dump(SessionScope::Current);
        assert!(has(&cur, "cmi.core.lesson_status"));
        assert!(!has(&cur, "cmi.core.score.raw"));

        // All: the data model never merges across a reset — it is the current attempt's
        // (lesson_status), never the pre-reset score.raw resurrected as a current value.
        let all = dump(SessionScope::All);
        assert!(has(&all, "cmi.core.lesson_status"));
        assert!(!has(&all, "cmi.core.score.raw"));

        // Scoped to the PAST attempt (session 1): must NOT leak the current attempt's
        // lesson_status — the cross-attempt leak the review caught.
        let past = dump(SessionScope::Ids { ids: vec![1] });
        assert!(!has(&past, "cmi.core.lesson_status"));
    }

    /// Prime Directive 1 + FR-REP-01: every event `kind` the store can emit must be a
    /// value the published `sessionEvent.kind` enum admits — otherwise a valid export
    /// (one carrying a `session-start` or `capture-truncated` marker) would fail
    /// validation against Conformica's own contract. The `markers` fixture exercises
    /// the cheaply-reachable markers end-to-end; this guards the full set, including
    /// `capture-truncated` (which needs a 32 MiB storm to reach). The match is
    /// exhaustive, so a new `EventKind` variant fails to compile until it is mapped
    /// here and added to the schema enum.
    #[test]
    fn every_event_kind_is_a_published_schema_enum_value() {
        let schema_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../schemas/conformica-report.v1.schema.json");
        let schema: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&schema_path).unwrap()).unwrap();
        let allowed: Vec<&str> = schema["$defs"]["sessionEvent"]["properties"]["kind"]["enum"]
            .as_array()
            .expect("sessionEvent.kind.enum is an array")
            .iter()
            .map(|v| v.as_str().expect("enum values are strings"))
            .collect();

        for kind in [
            EventKind::ScormCall,
            EventKind::SessionStart,
            EventKind::Reset,
            EventKind::ForceKill,
            EventKind::Closed,
            EventKind::CaptureTruncated,
        ] {
            let expected = match kind {
                EventKind::ScormCall => "scorm-call",
                EventKind::SessionStart => "session-start",
                EventKind::Reset => "reset",
                EventKind::ForceKill => "force-kill",
                EventKind::Closed => "closed",
                EventKind::CaptureTruncated => "capture-truncated",
            };
            assert_eq!(
                serde_json::to_value(kind).unwrap().as_str().unwrap(),
                expected,
                "EventKind serde rename drifted from the kebab-case the schema documents"
            );
            assert!(
                allowed.contains(&expected),
                "EventKind {expected:?} is absent from the published schema's \
                 sessionEvent.kind enum: {allowed:?}"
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

    #[test]
    fn an_unsupported_format_report_is_indeterminate_not_conformant() {
        // A cmi5 package: recognized, but Conformica does not evaluate it in Phase 1.
        // The report must NOT headline Conformant/-with-warnings (the false-positive
        // the audit caught) — it is Indeterminate, with honest "not evaluated"
        // coverage (no SCORM "manifest validation ran"), and the recompute agrees.
        let inputs = ReportInputs {
            package: LoadResult {
                name: "course.zip".to_string(),
                sha256: "0".repeat(64),
                format: Some(Format::Cmi5),
                label: Some("cmi5".to_string()),
                findings: crate::rules::attributed(vec![crate::findings::Finding::new(
                    crate::ingest::RULE_FORMAT_UNSUPPORTED,
                    Severity::Warning,
                    "recognized cmi5 package, but it is not yet supported",
                )]),
            },
            manifest_findings: Vec::new(),
            events: Vec::new(),
            version: "12",
            mastery: None,
            declares_sequencing: false,
            request: ScopeRequest::default(),
        };
        let report = build_report(&inputs, PINNED);
        assert_eq!(report.verdict.tier, VerdictTier::Indeterminate);
        // Honest coverage: no SCORM areas ran; the notice explains it wasn't evaluated
        // (NOT the SCORM-framed "manifest validation" / "not applicable to SCORM" lie).
        assert!(report.coverage.areas_run.is_empty());
        assert_eq!(report.coverage.session_count, 0);
        assert!(report
            .coverage
            .notices
            .iter()
            .any(|n| n.contains("does not evaluate it in Phase 1")));
        assert!(!report
            .coverage
            .notices
            .iter()
            .any(|n| n.contains("not applicable to a SCORM package")));
    }

    // ── HTML report (FR-REP-02) ──────────────────────────────────────────────

    /// FR-REP-02 acceptance: zero external resource references (lintable) and no JS.
    #[test]
    fn html_has_no_external_references_or_scripts() {
        for (name, build) in FIXTURES {
            let html = render_html(&build_report(&build(), PINNED));
            for needle in [
                "<script", "<link", "<iframe", " src=", " href=", "url(", "@import", "http://",
                "https://",
            ] {
                assert!(
                    !html.contains(needle),
                    "{name} HTML contains an external/script reference: {needle:?}"
                );
            }
            assert!(html.starts_with("<!DOCTYPE html>"));
        }
    }

    #[test]
    fn html_renders_the_verdict_and_findings() {
        let html = render_html(&build_report(&rich_inputs(), PINNED));
        assert!(html.contains("Non-conformant"));
        assert!(html.contains("RT-STATUS-VOCAB"));
        assert!(html.contains("Coverage"));
        assert!(html.contains("Event log")); // the appendix, since include_event_logs
        assert!(html.contains("simulated by Conformica")); // the mandatory disclosure
                                                           // The clean report shows the conformant banner and no-findings notes.
        let clean = render_html(&build_report(&clean_inputs(), PINNED));
        assert!(clean.contains("Conformant"));
        assert!(clean.contains("No findings."));
    }

    /// A manifest finding's line reaches both reports: `file:line` in the HTML's
    /// Where column, `location.line` in the JSON.
    #[test]
    fn manifest_finding_lines_show_in_both_reports() {
        let xml = "<manifest>\n  <organizations default=\"o\"><organization identifier=\"o\">\n    <item identifier=\"i\" identifierref=\"nowhere\"/>\n  </organization></organizations>\n  <resources/>\n</manifest>";
        let mut inputs = clean_inputs();
        inputs.manifest_findings = crate::rules::attributed(crate::manifest::parse(xml).1);
        let report = build_report(&inputs, PINNED);

        let json = serde_json::to_value(&report).unwrap();
        let manifest = &json["findings"]["static"]["manifest"];
        assert_eq!(manifest[0]["rule_id"], "VAL-DANGLING-IDENTIFIERREF");
        assert_eq!(manifest[0]["location"]["file"], "imsmanifest.xml");
        assert_eq!(manifest[0]["location"]["line"], 3);

        let html = render_html(&report);
        assert!(
            html.contains("<td class=\"mono\">imsmanifest.xml:3</td>"),
            "the Where column names the line"
        );
    }

    /// Prime Directive 3: ALL untrusted content — package name, finding messages
    /// AND citations, and the embedded event log (SCORM call args are content-
    /// controlled) — must be HTML-escaped so it can never inject markup/script.
    #[test]
    fn html_escapes_untrusted_content() {
        let mut inputs = clean_inputs();
        inputs.package.name = "<script>alert('xss')</script>".to_string();
        inputs.package.findings = crate::rules::attributed(vec![crate::findings::Finding::new(
            crate::ingest::RULE_FORMAT_UNSUPPORTED,
            Severity::Warning,
            "<img src=x onerror=alert(1)>",
        )
        .with_citation("<b>cite</b>")]);
        // A SCORM call whose args carry an injection, with the event log embedded.
        let mut store = SessionStore::default();
        store.start_session();
        store.record_scorm(vec![
            plain("Initialize"),
            set("<svg onload=alert(2)>", "</textarea><script>", "0"),
            plain("Terminate"),
        ]);
        inputs.events = store.events().to_vec();
        inputs.request.include_event_logs = true;

        let html = render_html(&build_report(&inputs, PINNED));
        // No raw markup from any field survives…
        for raw in [
            "<script>alert",
            "<img src=x",
            "<b>cite</b>",
            "<svg onload",
            "</textarea><script>",
        ] {
            assert!(!html.contains(raw), "unescaped: {raw}");
        }
        // …and the escaped forms are present (package name, message, args).
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&lt;svg onload"));
    }

    #[test]
    fn html_is_byte_identical_across_runs() {
        for (_, build) in FIXTURES {
            let report = build_report(&build(), PINNED);
            assert_eq!(render_html(&report), render_html(&report));
        }
    }

    /// FR-S20-08: a package that declares sequencing carries the verbatim notice in
    /// the report's coverage (JSON + HTML); one that doesn't, does not.
    #[test]
    fn sequencing_notice_appears_only_when_declared() {
        let notice = "sequencing declared but not exercised — navigation tested in flow-only mode";

        let mut inputs = clean_inputs();
        inputs.declares_sequencing = true;
        let report = build_report(&inputs, PINNED);
        assert!(report.coverage.notices.iter().any(|n| n == notice));
        assert!(render_html(&report).contains(notice));

        // No sequencing rule exists, so no verdict claims sequencing conformance
        // either way (FR-S20-08) — the report carries the notice, not a verdict.
        assert!(!report
            .ruleset
            .rules
            .iter()
            .any(|r| r.id.to_lowercase().contains("sequenc")));

        let without = build_report(&clean_inputs(), PINNED);
        assert!(!without.coverage.notices.iter().any(|n| n == notice));
    }

    /// FR-REP-03 acceptance: the scope selection is reflected accurately, and the
    /// default is the current attempt + static findings with no embedded logs.
    #[test]
    fn scope_selection_is_reflected_accurately() {
        let default = build_report(&clean_inputs(), PINNED); // ScopeRequest::default()
        assert!(!default.scope.include_event_logs);
        assert!(matches!(default.scope.sessions, SessionScope::Current));
        assert!(
            default.sessions[0].events.is_none(),
            "no log embedded by default"
        );

        let with_logs = build_report(&rich_inputs(), PINNED); // include_event_logs = true
        assert!(with_logs.scope.include_event_logs);
        assert!(
            with_logs.sessions[0].events.is_some(),
            "the full log is embedded when requested"
        );
    }
}
