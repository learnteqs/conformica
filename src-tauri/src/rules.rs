//! Conformance rule engine (FR-CNF-*): the rule registry as declared data
//! (CNF-01), the pure verdict tier (CNF-02), and fault attribution (CNF-04).
//!
//! Detection logic stays in the per-area modules (`ingest`/`manifest`/`runtime`)
//! — this module is the enumerable *catalog* over those rules plus the verdict.
//! Crucially, [`verdict_tier`] reads each finding's *own* severity, never the
//! catalog's, so a verdict can't depend on the catalog being in sync; the catalog
//! is the declared/enumerable view (`--list-rules`) and the attribution source.

use serde::Serialize;

use crate::coverage::Coverage;
use crate::findings::{Attribution, Finding, Severity};
use crate::{ingest, manifest, runtime};

/// The rule-corpus + detection-semantics version (FR-CNF-05), reported as
/// `tool.ruleset_version`. Bumps whenever a rule is added or its meaning changes —
/// independently of the report's `schema_version` (document shape) and the binary
/// version, so the corpus can grow without reshaping the report.
pub const RULESET_VERSION: &str = "6";

/// The area a rule belongs to — which checker produces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleArea {
    Ingest,
    Manifest,
    Runtime,
}

/// A rule as a declared unit (FR-CNF-01): stable id, title, severity, spec
/// citation, area, and fault attribution. Enumerable via [`rules`].
#[derive(Debug, Clone, Copy, Serialize)]
pub struct RuleMeta {
    pub id: &'static str,
    pub title: &'static str,
    pub severity: Severity,
    pub citation: &'static str,
    pub area: RuleArea,
    pub attribution: Attribution,
}

const CAM: &str = "[SCORM12]/[SCORM2004] CAM";
const RTE: &str = "[SCORM12]/[SCORM2004] RTE";
const PKG: &str = "[IMSCP] Content Packaging";
const XML_ENCODING: &str = "[XML] 1.0 §4.3.3";

/// Const constructor for a [`RuleMeta`] — keeps the `RULES` table terse.
const fn m(
    id: &'static str,
    title: &'static str,
    severity: Severity,
    citation: &'static str,
    area: RuleArea,
    attribution: Attribution,
) -> RuleMeta {
    RuleMeta {
        id,
        title,
        severity,
        citation,
        area,
        attribution,
    }
}

/// The active rule set. Ids are permanent — never reused for a different meaning
/// across releases (FR-CNF-01). Severity/citation here mirror what the detection
/// emits; the catalog is the declared view, the verdict uses the findings.
pub const RULES: &[RuleMeta] = &[
    // --- Ingestion: static defects in the package archive (package faults). ---
    m(
        ingest::RULE_ZIP_SLIP,
        "Zip entry escapes the package root",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_ARCHIVE_UNREADABLE,
        "Package archive is unreadable",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_ARCHIVE_CORRUPT,
        "Package archive is corrupt",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_ARCHIVE_ENCRYPTED,
        "Package archive is encrypted",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_ENTRY_UNREADABLE,
        "A package entry could not be read",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_ARCHIVE_TOO_LARGE,
        "Package archive exceeds the size limit",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_HASH_UNREADABLE,
        "Package could not be hashed for identity",
        Severity::Warning,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_FORMAT_MANIFEST_UNREADABLE,
        "Manifest present but unreadable for format detection",
        Severity::Warning,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_FORMAT_UNRECOGNIZED,
        "Package format not recognized",
        Severity::Error,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    m(
        ingest::RULE_FORMAT_UNSUPPORTED,
        "Recognized format not yet supported",
        Severity::Warning,
        PKG,
        RuleArea::Ingest,
        Attribution::Package,
    ),
    // --- Manifest: static structural validation (package faults). ---
    m(
        manifest::RULE_MALFORMED_XML,
        "imsmanifest.xml is not well-formed XML",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_UNDECLARED_NS,
        "Known SCORM namespace prefix used but not declared",
        Severity::Warning,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_UNDECLARED_NS_FOREIGN,
        "Unknown namespace prefix used but not declared",
        Severity::Warning,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_NO_MANIFEST,
        "Root element is not <manifest>",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MISSING_ORGANIZATIONS,
        "<organizations> is missing",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_DUPLICATE_IDENTIFIER,
        "Duplicate identifier",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_DANGLING_IDENTIFIERREF,
        "identifierref resolves to no resource",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MISSING_HREF,
        "Launchable item's resource has no href",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MISSING_FILE,
        "Referenced file is missing from the package",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_UNREFERENCED_FILE,
        "File present but not referenced by the manifest",
        Severity::Info,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MISSING_IDENTIFIER,
        "Required identifier is missing",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_DANGLING_DEFAULT_ORG,
        "Default organization names no <organization>",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MANIFEST_TOO_DEEP,
        "Manifest nesting exceeds the supported depth",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MANIFEST_TOO_LARGE,
        "Manifest exceeds the parse size limit",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_MANIFEST_UNREADABLE,
        "imsmanifest.xml could not be read",
        Severity::Error,
        CAM,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    m(
        manifest::RULE_ENCODING_MISMATCH,
        "imsmanifest.xml is not in the encoding it declares",
        Severity::Error,
        XML_ENCODING,
        RuleArea::Manifest,
        Attribution::Package,
    ),
    // --- Runtime: invalid-state API calls observed at runtime (content faults). ---
    m(
        runtime::RULE_CALL_BEFORE_INIT,
        "API call before Initialize",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_CALL_AFTER_TERMINATE,
        "API call after Terminate",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_ALREADY_INITIALIZED,
        "Initialize when already initialized",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_NEVER_TERMINATED,
        "Session initialized but never terminated",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_NO_SESSION,
        "Launched lesson never opened a SCORM session: its runtime behaviour was not tested",
        Severity::Warning,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_CAPTURE_TRUNCATED,
        "Capture truncated — verdict over a partial session",
        Severity::Warning,
        RTE,
        RuleArea::Runtime,
        Attribution::Environment,
    ),
    m(
        runtime::RULE_STATUS_VOCAB,
        "Content set a status to an invalid vocabulary value",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_COMPLETION_SUCCESS,
        "success_status='passed' without completion_status='completed'",
        Severity::Info,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_OBJECTIVE_ID_UNIQUE,
        "Objective id reused across indices in one session",
        Severity::Warning,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_SUSPEND_DATA_SPM,
        "suspend_data exceeds the spec SPM",
        Severity::Warning,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_EXIT_CONSISTENCY,
        "exit='suspend' but no suspend_data written",
        Severity::Warning,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_INTERACTION_RESPONSE,
        "Content wrote an invalid interaction value",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_READONLY_WRITE,
        "Content attempted to write a read-only element",
        Severity::Info,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_NAV_REQUEST,
        "Content made an invalid navigation request",
        Severity::Error,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_CREDIT_MODE,
        "Tracking written in browse/review or no-credit mode",
        Severity::Warning,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
    m(
        runtime::RULE_MASTERY_SCORE,
        "lesson_status looks inconsistent with score vs masteryscore",
        Severity::Info,
        RTE,
        RuleArea::Runtime,
        Attribution::Content,
    ),
];

/// All declared rules (FR-CNF-01 enumeration; backs `--list-rules` / the UI).
pub fn rules() -> &'static [RuleMeta] {
    RULES
}

/// A rule's declared metadata by id, if registered.
pub fn meta(rule_id: &str) -> Option<&'static RuleMeta> {
    RULES.iter().find(|r| r.id == rule_id)
}

/// Set each finding's attribution from the registry (FR-CNF-04). A finding whose
/// rule isn't registered keeps its default (`content`). Applied where findings
/// are gathered for the UI/report, so attribution has a single source.
pub fn attributed(mut findings: Vec<Finding>) -> Vec<Finding> {
    for f in &mut findings {
        if let Some(meta) = meta(&f.rule_id) {
            f.attribution = meta.attribution;
        }
    }
    findings
}

/// A conformance verdict tier for a scope (FR-CNF-02). Always reported alongside
/// a coverage statement (CNF-03), which qualifies what the tier is based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VerdictTier {
    NonConformant,
    /// Capture was truncated (a call storm or oversized values), so the session
    /// couldn't be fully observed — it can be certified neither conformant nor
    /// non-conformant (FR-CNF-02 / Prime Directive 1).
    Indeterminate,
    /// Nothing wrong was seen, but there was no runtime behaviour to judge: no SCO was
    /// launched, or a launched one never opened a SCORM session. Untested is never
    /// reported as passing (FR-CNF-02 / Prime Directive 1).
    NotTested,
    ConformantWithWarnings,
    Conformant,
}

/// A coverage-qualified verdict for a scope (FR-CNF-02 + CNF-03): the tier plus
/// the coverage statement that says what the tier is based on — so it's never a
/// blanket "conformant".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verdict {
    pub tier: VerdictTier,
    pub coverage: Coverage,
}

/// Pure verdict tier over a finding set (FR-CNF-02): any error → non-conformant;
/// else a capture-truncated finding → indeterminate (the session couldn't be fully
/// observed, so it can't be certified either way — Prime Directive 1); else nothing
/// `launched` in the scope, or a launched lesson that never opened a session → not
/// tested; else any warning → conformant-with-warnings; else conformant. `info` findings
/// don't move the tier. An observed error still dominates a truncation — a violation we *did*
/// see is real — so truncation only matters when there's no error.
pub fn verdict_tier(findings: &[Finding], launched: bool) -> VerdictTier {
    // A package Conformica could not evaluate against a supported spec — a
    // recognized-but-unsupported format (cmi5/xAPI/AICC) or one it could not
    // recognize at all — yields NO conformance verdict, only Indeterminate. Checked
    // FIRST so the unrecognized finding's load-Error severity can't masquerade as a
    // NonConformant *conformance* verdict: Conformica never claims Conformant on a
    // package it didn't test, nor a conformance failure it didn't evaluate (Prime
    // Directive 1). The finding itself explains which case it is.
    if findings.iter().any(|f| {
        f.rule_id == ingest::RULE_FORMAT_UNSUPPORTED
            || f.rule_id == ingest::RULE_FORMAT_UNRECOGNIZED
    }) {
        VerdictTier::Indeterminate
    } else if findings.iter().any(|f| f.severity == Severity::Error) {
        VerdictTier::NonConformant
    } else if findings.iter().any(|f| {
        // Capture truncated (session not fully observed), or the manifest used an
        // undeclared FOREIGN namespace prefix — recovery matched by local name and
        // discarded the URI, so Conformica can't certify the recovered SCORM-semantic
        // elements aren't foreign content. Checked AFTER the error fold: a genuine,
        // namespace-protected structural error (missing file, dangling ref) is reliable
        // and still NonConformant. Both are "couldn't fully evaluate", not a verdict.
        f.rule_id == runtime::RULE_CAPTURE_TRUNCATED
            || f.rule_id == manifest::RULE_UNDECLARED_NS_FOREIGN
    }) {
        VerdictTier::Indeterminate
    } else if !launched
        || findings
            .iter()
            .any(|f| f.rule_id == runtime::RULE_NO_SESSION)
    {
        VerdictTier::NotTested
    } else if findings.iter().any(|f| f.severity == Severity::Warning) {
        VerdictTier::ConformantWithWarnings
    } else {
        VerdictTier::Conformant
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(rule_id: &str, severity: Severity) -> Finding {
        Finding::new(rule_id, severity, "x")
    }

    #[test]
    fn untested_is_never_conformant() {
        use VerdictTier::*;
        let no_session = finding(runtime::RULE_NO_SESSION, Severity::Warning);
        let warning = finding("r", Severity::Warning);
        let error = finding("r", Severity::Error);
        let trunc = finding(runtime::RULE_CAPTURE_TRUNCATED, Severity::Warning);
        // Nothing launched, or a launched lesson that never opened a session.
        assert_eq!(verdict_tier(&[], false), NotTested);
        assert_eq!(
            verdict_tier(std::slice::from_ref(&warning), false),
            NotTested
        );
        assert_eq!(
            verdict_tier(&[no_session.clone(), warning], true),
            NotTested
        );
        // What was seen still counts.
        assert_eq!(
            verdict_tier(std::slice::from_ref(&error), false),
            NonConformant
        );
        assert_eq!(
            verdict_tier(&[no_session.clone(), error], true),
            NonConformant
        );
        assert_eq!(verdict_tier(&[no_session, trunc], true), Indeterminate);
    }

    #[test]
    fn verdict_tier_truth_table() {
        use VerdictTier::*;
        assert_eq!(verdict_tier(&[], true), Conformant);
        assert_eq!(
            verdict_tier(&[finding("r", Severity::Info)], true),
            Conformant
        );
        assert_eq!(
            verdict_tier(&[finding("r", Severity::Warning)], true),
            ConformantWithWarnings
        );
        assert_eq!(
            verdict_tier(
                &[
                    finding("r", Severity::Info),
                    finding("r", Severity::Warning)
                ],
                true
            ),
            ConformantWithWarnings
        );
        assert_eq!(
            verdict_tier(&[finding("r", Severity::Error)], true),
            NonConformant
        );
        // An error dominates regardless of accompanying warnings/info.
        assert_eq!(
            verdict_tier(
                &[
                    finding("r", Severity::Warning),
                    finding("r", Severity::Error),
                    finding("r", Severity::Info),
                ],
                true
            ),
            NonConformant
        );
        // A capture-truncated finding → Indeterminate (can't certify either way),
        // dominating warnings/info but never an observed error.
        let trunc = finding(runtime::RULE_CAPTURE_TRUNCATED, Severity::Warning);
        assert_eq!(
            verdict_tier(std::slice::from_ref(&trunc), true),
            Indeterminate
        );
        assert_eq!(
            verdict_tier(&[finding("r", Severity::Warning), trunc.clone()], true),
            Indeterminate
        );
        assert_eq!(
            verdict_tier(&[finding("r", Severity::Error), trunc], true),
            NonConformant
        );
    }

    #[test]
    fn undeclared_foreign_namespace_is_indeterminate_known_is_just_a_warning() {
        use VerdictTier::*;
        // A KNOWN-SCORM-prefix undeclared-NS is a plain Warning → Conformant-with-warnings
        // (the maintainer's case: recovery by local name is faithful, lenient LMSs run it).
        // It must NOT headline Non-conformant.
        assert_eq!(
            verdict_tier(
                &[finding(manifest::RULE_UNDECLARED_NS, Severity::Warning)],
                true
            ),
            ConformantWithWarnings
        );
        // A FOREIGN undeclared prefix → Indeterminate: recovery discarded the URI, so the
        // recovered SCORM-semantic elements can't be certified — the smaller lie than the
        // false certification a Warning tier would give.
        let foreign = finding(manifest::RULE_UNDECLARED_NS_FOREIGN, Severity::Warning);
        assert_eq!(
            verdict_tier(std::slice::from_ref(&foreign), true),
            Indeterminate
        );
        assert_eq!(
            verdict_tier(&[finding("r", Severity::Warning), foreign.clone()], true),
            Indeterminate
        );
        // ...but a genuine (namespace-protected) structural error is reliable and still
        // dominates — NonConformant, not Indeterminate.
        assert_eq!(
            verdict_tier(
                &[
                    finding(manifest::RULE_NO_MANIFEST, Severity::Error),
                    foreign
                ],
                true
            ),
            NonConformant
        );
    }

    #[test]
    fn an_unevaluated_format_is_indeterminate_never_conformant_or_non_conformant() {
        use VerdictTier::*;
        // A recognized-but-unsupported format (cmi5/xAPI/AICC) is a Warning; without
        // this rule it would headline "Conformant with warnings" — a false-positive
        // conformance claim on a package Conformica never evaluated (Prime Directive 1).
        let unsupported = finding(ingest::RULE_FORMAT_UNSUPPORTED, Severity::Warning);
        assert_eq!(
            verdict_tier(std::slice::from_ref(&unsupported), true),
            Indeterminate
        );
        // An unrecognized format is a load Error; it must NOT masquerade as a
        // NonConformant *conformance* verdict — Conformica didn't evaluate it.
        let unrecognized = finding(ingest::RULE_FORMAT_UNRECOGNIZED, Severity::Error);
        assert_eq!(
            verdict_tier(std::slice::from_ref(&unrecognized), true),
            Indeterminate
        );
        // The not-evaluated rule is checked first, so it wins over the error fold.
        assert_eq!(
            verdict_tier(&[unrecognized, finding("r", Severity::Error)], true),
            Indeterminate
        );
        // It does NOT fire for an actual SCORM package (no format finding): a real
        // error there is still NonConformant.
        assert_eq!(
            verdict_tier(&[finding("RT-NEVER-TERMINATED", Severity::Error)], true),
            NonConformant
        );
    }

    #[test]
    fn registry_ids_are_unique() {
        let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "duplicate rule id in the registry");
    }

    #[test]
    fn registry_ids_match_their_area_prefix() {
        for r in RULES {
            let prefix = match r.area {
                RuleArea::Ingest => "ING-",
                RuleArea::Manifest => "VAL-",
                RuleArea::Runtime => "RT-",
            };
            assert!(r.id.starts_with(prefix), "{} in wrong area", r.id);
        }
    }

    #[test]
    fn registry_covers_every_area_and_is_the_expected_size() {
        // Phase-1 rules: 10 ING + 15 VAL + 15 RT (5 lifecycle + 10 data-model). VAL gained
        // VAL-UNDECLARED-NS-FOREIGN; RT gained RT-READONLY-WRITE (read-only write notice)
        // and RT-NO-SESSION (a launched lesson that tested nothing). VAL gained
        // VAL-ENCODING-MISMATCH (encoding declaration contradicts the bytes).
        assert!(meta(ingest::RULE_ZIP_SLIP).is_some());
        assert!(meta(manifest::RULE_MALFORMED_XML).is_some());
        assert!(meta(manifest::RULE_UNDECLARED_NS_FOREIGN).is_some());
        assert!(meta(runtime::RULE_CALL_BEFORE_INIT).is_some());
        assert!(meta(runtime::RULE_STATUS_VOCAB).is_some());
        assert!(meta(runtime::RULE_INTERACTION_RESPONSE).is_some());
        assert!(meta(runtime::RULE_READONLY_WRITE).is_some());
        assert!(meta(runtime::RULE_MASTERY_SCORE).is_some());
        assert!(meta(runtime::RULE_NO_SESSION).is_some());
        assert!(meta(manifest::RULE_ENCODING_MISMATCH).is_some());
        assert_eq!(RULES.len(), 42);
    }

    #[test]
    fn attribution_comes_from_the_registry() {
        let out = attributed(vec![
            finding(runtime::RULE_CALL_BEFORE_INIT, Severity::Error),
            finding(manifest::RULE_MALFORMED_XML, Severity::Error),
            finding("UNKNOWN-RULE", Severity::Error),
        ]);
        assert_eq!(out[0].attribution, Attribution::Content); // runtime → content
        assert_eq!(out[1].attribution, Attribution::Package); // manifest → package
        assert_eq!(out[2].attribution, Attribution::Content); // unknown → default
    }
}
