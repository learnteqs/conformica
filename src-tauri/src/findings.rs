//! Findings: the first-class observations (error / warning / info) that every
//! ingestion check, static validator, and conformance rule produces. One
//! findings model, identical in the inspector and the exported report
//! (FR-VAL-07). Each finding carries a stable rule id, a severity, a human
//! message, an optional source location, and an optional governing-spec
//! citation. The same inputs must always yield findings with stable ids and
//! stable ordering, so reports are byte-reproducible.

use serde::{Deserialize, Serialize};

/// Severity of a finding. `error` = a spec violation; `warning` = an
/// interoperability risk / SHOULD-violation; `info` = an observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Who a finding attributes the fault to (FR-CNF-04). `content` = the package's
/// content misbehaved at runtime; `package` = a static defect in the package
/// itself (manifest/ingest); `environment` = a Conformica limitation, not the
/// package's fault. An uncertain finding stays a `warning` with both-sided
/// wording rather than a confident `error`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Attribution {
    #[default]
    Content,
    Package,
    Environment,
}

/// Where a finding originates, when derivable: a file (a zip entry or an
/// extracted path) and an optional 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

impl Location {
    /// A whole-file location (no specific line).
    pub fn file(file: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            line: None,
        }
    }

    /// A location at a specific 1-based line within a file.
    pub fn line(file: impl Into<String>, line: u32) -> Self {
        Self {
            file: file.into(),
            line: Some(line),
        }
    }
}

/// One validation / conformance observation. Findings render identically in the
/// inspector and the exported report (FR-VAL-07).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable rule id (e.g. `ING-002`). Never reused for a different meaning
    /// across releases (FR-CNF-01).
    pub rule_id: String,
    pub severity: Severity,
    /// Fault attribution (FR-CNF-04); set from the rule registry when findings
    /// are gathered. Defaults to `content` so older reports deserialize cleanly.
    #[serde(default)]
    pub attribution: Attribution,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    /// Governing-spec citation, where the finding traces to one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub citation: Option<String>,
    /// Identifier of the manifest node (organization/item/resource) this finding
    /// is about, so the tree can surface it on the node (FR-UI-01). `None` for
    /// manifest-level findings with no single owning node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The `seq` of the session event that triggered this finding, so the
    /// conformance panel and report can jump-link to the offending API call
    /// (FR-UI-04). `None` for static (manifest/ingest) findings and for
    /// session-level findings with no single triggering call (e.g. a session that
    /// never terminated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_seq: Option<u64>,
}

impl Finding {
    /// A finding with just the required fields; attach a location/citation with
    /// the builder methods.
    pub fn new(rule_id: impl Into<String>, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            rule_id: rule_id.into(),
            severity,
            attribution: Attribution::Content,
            message: message.into(),
            location: None,
            citation: None,
            node: None,
            event_seq: None,
        }
    }

    /// Set the fault attribution (FR-CNF-04).
    pub fn with_attribution(mut self, attribution: Attribution) -> Self {
        self.attribution = attribution;
        self
    }

    /// Link this finding to the session event (`seq`) that triggered it, for the
    /// conformance panel's jump-link to the offending API call (FR-UI-04).
    pub fn with_event(mut self, seq: u64) -> Self {
        self.event_seq = Some(seq);
        self
    }

    /// Attach the source location this finding refers to.
    pub fn with_location(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }

    /// Attach the manifest node identifier this finding is about (FR-UI-01). An
    /// empty id (an element missing its required identifier) is treated as no
    /// anchor, so id-less nodes don't all collide on `""`.
    pub fn with_node(mut self, node: impl Into<String>) -> Self {
        let node = node.into();
        self.node = if node.is_empty() { None } else { Some(node) };
        self
    }

    /// Attach the governing-spec citation this finding traces to.
    pub fn with_citation(mut self, citation: impl Into<String>) -> Self {
        self.citation = Some(citation.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&Severity::Error).unwrap(),
            "\"error\""
        );
        assert_eq!(
            serde_json::to_string(&Severity::Warning).unwrap(),
            "\"warning\""
        );
        assert_eq!(serde_json::to_string(&Severity::Info).unwrap(), "\"info\"");
    }

    #[test]
    fn finding_has_a_stable_shape_and_omits_empty_optionals() {
        let finding = Finding::new("ING-001", Severity::Error, "boom");
        let json = serde_json::to_value(&finding).unwrap();

        assert_eq!(json["rule_id"], "ING-001");
        assert_eq!(json["severity"], "error");
        assert_eq!(json["message"], "boom");
        assert!(json.get("location").is_none(), "empty location is omitted");
        assert!(json.get("citation").is_none(), "empty citation is omitted");
    }

    #[test]
    fn finding_round_trips_with_location_and_citation() {
        let finding = Finding::new("VAL-001", Severity::Warning, "dangling identifierref")
            .with_location(Location::line("imsmanifest.xml", 12))
            .with_citation("[SCORM12] CAM");

        let json = serde_json::to_string(&finding).unwrap();
        let restored: Finding = serde_json::from_str(&json).unwrap();

        assert_eq!(finding, restored);
        assert_eq!(restored.location.unwrap().line, Some(12));
    }
}
