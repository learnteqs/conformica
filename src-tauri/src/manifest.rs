//! SCORM manifest parsing and static validation (FR-VAL-01/02/03): parse
//! `imsmanifest.xml` into an organizations → items → resources tree with launch
//! URLs, reporting findings in one pass (never aborting on the first issue).
//! roxmltree gives a read-only DOM; elements/attributes are matched by *local*
//! name so the namespace prefixes (imscp/adlcp/imsss) don't matter.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;

use crate::findings::{Finding, Location, Severity};
use crate::ingest::ScormVersion;
use crate::xmltext::XmlText;

const CAM: &str = "[SCORM12]/[SCORM2004] CAM";
const XML_ENCODING: &str = "[XML] 1.0 §4.3.3";

/// `imsmanifest.xml` is not well-formed XML.
pub const RULE_MALFORMED_XML: &str = "VAL-MALFORMED-XML";
/// The manifest uses *known SCORM/CP* namespace prefixes it never declares (a
/// malformed-namespace authoring-tool defect — e.g. `_xmlns:` instead of `xmlns:`).
/// Because the local names ARE the SCORM vocabulary, recovery-by-local-name is
/// faithful: a strict validator (and the ADL CTS) rejects the package, but lenient
/// LMSs run it identically — a **Warning**, not a conformance failure.
pub const RULE_UNDECLARED_NS: &str = "VAL-UNDECLARED-NS";
/// The manifest uses an *unknown / foreign* namespace prefix it never declares.
/// Recovery matches by local name and discards the URI, so Conformica cannot vouch
/// that the local-name-matched elements are the SCORM elements they resemble (they
/// could be foreign content) — the honest tier is **Indeterminate**, not a Warning
/// (which would wrongly certify) nor an Error (which would assert a failure it didn't
/// establish). See [`recovery_is_faithful`].
pub const RULE_UNDECLARED_NS_FOREIGN: &str = "VAL-UNDECLARED-NS-FOREIGN";
/// The document root element is not `<manifest>`.
pub const RULE_NO_MANIFEST: &str = "VAL-NO-MANIFEST";
/// `<organizations>` is missing entirely.
pub const RULE_MISSING_ORGANIZATIONS: &str = "VAL-MISSING-ORGANIZATIONS";
/// Two elements share an identifier (identifiers must be unique).
pub const RULE_DUPLICATE_IDENTIFIER: &str = "VAL-DUPLICATE-IDENTIFIER";
/// An item's `identifierref` resolves to no resource.
pub const RULE_DANGLING_IDENTIFIERREF: &str = "VAL-DANGLING-IDENTIFIERREF";
/// A launchable item references a resource that has no `href`.
pub const RULE_MISSING_HREF: &str = "VAL-MISSING-HREF";
/// A referenced file is not present in the extracted package.
pub const RULE_MISSING_FILE: &str = "VAL-MISSING-FILE";
/// A file is present in the package but not referenced by the manifest.
pub const RULE_UNREFERENCED_FILE: &str = "VAL-UNREFERENCED-FILE";
/// A required `identifier` is missing on an `<organization>`/`<item>`/`<resource>`.
pub const RULE_MISSING_IDENTIFIER: &str = "VAL-MISSING-IDENTIFIER";
/// `organizations@default` names an organization that does not exist.
pub const RULE_DANGLING_DEFAULT_ORG: &str = "VAL-DANGLING-DEFAULT-ORG";
/// Item nesting is deeper than Conformica will parse (adversarial-input guard).
pub const RULE_MANIFEST_TOO_DEEP: &str = "VAL-MANIFEST-TOO-DEEP";
/// `imsmanifest.xml` is larger than Conformica will parse (OOM guard).
pub const RULE_MANIFEST_TOO_LARGE: &str = "VAL-MANIFEST-TOO-LARGE";
/// `imsmanifest.xml` could not be read from the package.
pub const RULE_MANIFEST_UNREADABLE: &str = "VAL-MANIFEST-UNREADABLE";
/// The XML declaration of `imsmanifest.xml` names another encoding than the one
/// its bytes are in (a fatal error under XML 1.0 §4.3.3).
pub const RULE_ENCODING_MISMATCH: &str = "VAL-ENCODING-MISMATCH";

/// Element nesting beyond this depth is treated as adversarial and rejected
/// before parsing. Real SCORM trees are only a handful of levels deep; this keeps
/// pathological input from overflowing the stack — in roxmltree's own parse/drop
/// recursion as well as ours — before any tree is built (Prime Directive 2).
const MAX_ELEMENT_DEPTH: usize = 100;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Manifest {
    pub identifier: Option<String>,
    pub version: ScormVersion,
    pub default_organization: Option<String>,
    pub organizations: Vec<Organization>,
    pub resources: Vec<Resource>,
    /// Line of the `<manifest>` start tag in `imsmanifest.xml`, for findings about
    /// something the manifest lacks. Internal: findings carry it, the tree doesn't.
    #[serde(skip)]
    pub line: Option<u32>,
    /// Line of the `<organizations>` start tag, when present.
    #[serde(skip)]
    pub organizations_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Organization {
    pub identifier: String,
    pub title: Option<String>,
    pub items: Vec<Item>,
    /// Line of the `<organization>` start tag (for findings only).
    #[serde(skip)]
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub identifier: String,
    pub title: Option<String>,
    pub identifierref: Option<String>,
    pub parameters: Option<String>,
    /// Resolved launch URL (resource href + xml:base + item parameters) when the
    /// item points at a resource with an href; `None` for container items.
    pub launch_url: Option<String>,
    /// Parsed `<imsss:sequencing>` (for display only; executing is out of scope,
    /// FR-S20-08). `None` when the item has no sequencing.
    pub sequencing: Option<Sequencing>,
    /// `<adlcp:masteryscore>` (1.2) → initial `cmi.student_data.mastery_score`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mastery_score: Option<String>,
    /// `<adlcp:datafromlms>` (1.2) / `<adlcp:dataFromLMS>` (2004) → `cmi.launch_data`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_from_lms: Option<String>,
    /// `<adlcp:completionThreshold>` (2004) → initial `cmi.completion_threshold`
    /// (FR-S20-05). Already reduced to the seed value (`minProgressMeasure` attr, or
    /// legacy element text, or the `completedByMeasure="true"` default of `1.0`); only
    /// a well-formed 0.0–1.0 decimal is kept, else `None` so a bad value can never seed
    /// a false `completion_status` (Prime Directive 1). 2004-only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion_threshold: Option<String>,
    /// The primary objective's `<imsss:minNormalizedMeasure>` (2004) →
    /// `cmi.scaled_passing_score`, **only when** `satisfiedByMeasure="true"`
    /// (FR-S20-05; ADL RTE §4.2.22.1). A well-formed −1.0–1.0 decimal, else `None`.
    /// 2004-only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scaled_passing_score: Option<String>,
    pub items: Vec<Item>,
    /// Line of the `<item>` start tag (for findings only).
    #[serde(skip)]
    pub line: Option<u32>,
}

/// A parsed (not executed) `<imsss:sequencing>` summary for display (FR-VAL-03).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sequencing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_mode: Option<ControlMode>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objective_ids: Vec<String>,
    pub has_limit_conditions: bool,
    pub has_rollup_rules: bool,
    pub has_sequencing_rules: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControlMode {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forward_only: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScormType {
    Sco,
    Asset,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resource {
    pub identifier: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub scorm_type: Option<ScormType>,
    pub href: Option<String>,
    /// Effective xml:base for this resource (manifest + resources + resource).
    pub xml_base: Option<String>,
    pub files: Vec<String>,
    /// Line of the `<resource>` start tag (for findings only).
    #[serde(skip)]
    pub line: Option<u32>,
    /// Line of each `<file>` element, parallel to `files` (for findings only).
    #[serde(skip)]
    pub file_lines: Vec<Option<u32>>,
}

/// Cap on namespace-recovery iterations (each declares one missing prefix) — far
/// above any real manifest's prefix count; a guard against a pathological loop.
const MAX_UNDECLARED_PREFIXES: usize = 32;

/// Cap on roxmltree's node arena. roxmltree pre-sizes its arena from the number of
/// `<` bytes and holds every node in a flat Vec, so a manifest packed with millions
/// of tiny elements (a ~64 MiB `<item/>` bomb) would allocate hundreds of MiB with
/// no bound. Far above any real manifest; exceeding it surfaces as a malformed-XML
/// finding like any other parse error (Prime Directive 2).
const MAX_XML_NODES: u32 = 1_000_000;

/// Namespace recovery re-parses and re-copies the WHOLE document once per missing
/// prefix (up to `MAX_UNDECLARED_PREFIXES` times), so on a multi-MiB document it
/// becomes a re-parse/re-copy storm. Real manifests needing recovery are a few KiB;
/// above this size we skip recovery (a single parse reports the namespace error)
/// rather than thrash (Prime Directive 2).
const MAX_NAMESPACE_RECOVERY_BYTES: usize = 256 * 1024;

/// Parse XML with the node-arena cap applied (see [`MAX_XML_NODES`]). All manifest
/// parsing goes through here so no path can build an unbounded arena. `allow_dtd`
/// stays at its default (false), so DTD/entity-expansion bombs remain rejected.
fn parse_xml(xml: &str) -> Result<Document<'_>, roxmltree::Error> {
    Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: MAX_XML_NODES,
            ..Default::default()
        },
    )
}

/// Whether recovering an undeclared `prefix` by local name is FAITHFUL — i.e. cannot
/// have absorbed foreign content that merely shares a SCORM local name. True for two
/// groups (compared case-insensitively): the SCORM / IMS-CP **vocabulary** prefixes,
/// whose local names ARE the SCORM data model; and the standard XML **schema/metadata**
/// prefixes (`xsi`, `xlink`, Dublin Core `dc`/`dcterms`, the predeclared `xml`), which
/// carry only schema hints or metadata leaves and never define SCORM structure — an
/// undeclared `xsi:schemaLocation` is on nearly every real 2004 manifest. A prefix
/// OUTSIDE both groups is genuinely foreign: recovery may have mis-assembled the tree,
/// which Conformica cannot vouch for ([`RULE_UNDECLARED_NS_FOREIGN`]).
fn recovery_is_faithful(prefix: &str) -> bool {
    const FAITHFUL: [&str; 12] = [
        // SCORM / IMS-CP vocabulary (local names ARE the SCORM model).
        "imscp", "adlcp", "adlseq", "adlnav", "imsss", "imsmd", "lom",
        // Standard schema/metadata prefixes (never define SCORM structure).
        "xsi", "xlink", "dc", "dcterms", "xml",
    ];
    FAITHFUL.iter().any(|k| prefix.eq_ignore_ascii_case(k))
}

/// Whether `prefix` is an artifact of the `xmlns` MANGLING itself, not real content —
/// when a tool corrupts `xmlns:adlcp=…` into the attribute `_xmlns:adlcp=…`, roxmltree
/// reports `_xmlns` as an undeclared prefix. It is the corruption's own marker (never an
/// element/vocabulary), so it must not be counted as undeclared content nor drag the
/// finding to the foreign tier.
fn is_xmlns_mangling_artifact(prefix: &str) -> bool {
    prefix.eq_ignore_ascii_case("_xmlns") || prefix.eq_ignore_ascii_case("xmlns")
}

/// Recover from undeclared namespace prefixes by declaring each on the root with a
/// placeholder URI (Conformica matches by local name, so the URI is irrelevant).
/// roxmltree reports one undeclared prefix at a time, so declare-and-retry until it
/// parses, a different error appears, or the cap is hit. Returns the rewritten XML
/// (when any prefix was declared) and the list of recovered prefixes.
fn declare_missing_namespaces(xml: &str) -> (Option<String>, Vec<String>) {
    let mut current = xml.to_string();
    let mut recovered: Vec<String> = Vec::new();
    for _ in 0..MAX_UNDECLARED_PREFIXES {
        match parse_xml(&current) {
            Err(roxmltree::Error::UnknownNamespace(prefix, _)) if !recovered.contains(&prefix) => {
                match inject_root_namespace(&current, &prefix) {
                    Some(next) => {
                        current = next;
                        recovered.push(prefix);
                    }
                    None => break,
                }
            }
            // Parsed cleanly, a different error, or the same prefix recurred.
            _ => break,
        }
    }
    if recovered.is_empty() {
        (None, recovered)
    } else {
        (Some(current), recovered)
    }
}

/// Insert an `xmlns:<prefix>` declaration (placeholder URI) into the root
/// `<manifest>` start tag. The prefix comes from roxmltree (a valid XML name), so
/// it can't break out of the declaration. `None` if the root tag isn't found.
fn inject_root_namespace(xml: &str, prefix: &str) -> Option<String> {
    let at = root_manifest_tag_end(xml)?;
    let decl = format!(" xmlns:{prefix}=\"conformica:undeclared-namespace\"");
    let mut out = String::with_capacity(xml.len() + decl.len());
    out.push_str(&xml[..at]);
    out.push_str(&decl);
    out.push_str(&xml[at..]);
    Some(out)
}

/// Byte offset just after the root `<manifest` tag name, skipping any occurrence
/// inside a preceding comment (a comment may contain the literal text). Indices
/// are on ASCII `<manifest`/`<!--`/`-->` boundaries, so slicing stays valid.
fn root_manifest_tag_end(xml: &str) -> Option<usize> {
    // Single forward pass tracking comment state — O(n), not the O(n^2) of
    // rfind-ing the whole prefix at every `<manifest` occurrence (which a manifest
    // full of comment-embedded `<manifest` literals would weaponize). Byte-based so
    // an index never lands mid-codepoint; all the markers are ASCII.
    let bytes = xml.as_bytes();
    let mut i = 0;
    let mut in_comment = false;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if in_comment {
            if rest.starts_with(b"-->") {
                in_comment = false;
                i += 3;
            } else {
                i += 1;
            }
        } else if rest.starts_with(b"<!--") {
            in_comment = true;
            i += 4;
        } else if rest.starts_with(b"<manifest") {
            return Some(i + "<manifest".len());
        } else {
            i += 1;
        }
    }
    None
}

/// Check that the encoding declaration of a decoded `imsmanifest.xml` agrees with
/// the encoding its bytes are in (see `xmltext::declaration_mismatch`). The
/// manifest is still parsed and checked as read: Conformica reports the
/// contradiction rather than refusing a package lenient parsers may run.
pub(crate) fn check_encoding(xml: &XmlText) -> Option<Finding> {
    let why = crate::xmltext::declaration_mismatch(xml)?;
    Some(
        Finding::new(
            RULE_ENCODING_MISMATCH,
            Severity::Error,
            format!(
                "imsmanifest.xml is not in the encoding it declares: {why}. XML 1.0 makes this a \
                 fatal error, so strict XML parsers, and LMSs that use them, may reject the \
                 manifest. Conformica read it as {}. Make the declaration match the file, or \
                 save the file in the encoding the declaration names",
                xml.encoding.label()
            ),
        )
        // The declaration, present or missing, belongs on the first line.
        .with_location(manifest_line(Some(1)))
        .with_citation(XML_ENCODING),
    )
}

/// Parse `imsmanifest.xml` into a [`Manifest`] tree plus parse-level findings.
/// Structural validation (dangling refs, duplicate ids, file inventory, …) is
/// layered on top of this tree in the following steps.
pub fn parse(xml: &str) -> (Option<Manifest>, Vec<Finding>) {
    let mut findings = Vec::new();

    // Reject pathological nesting before handing the document to roxmltree, whose
    // parse/drop recurses and would otherwise overflow the stack (Prime Directive 2).
    if max_element_depth(xml) > MAX_ELEMENT_DEPTH {
        findings.push(structural(
            RULE_MANIFEST_TOO_DEEP,
            format!("element nesting exceeds the supported depth of {MAX_ELEMENT_DEPTH}"),
            None,
        ));
        return (None, findings);
    }

    // A common authoring-tool defect is using namespace prefixes (`imsss:`,
    // `adlcp:`, …) without declaring them — e.g. the declarations get mangled to
    // `_xmlns:` attributes. Lenient LMSs accept it by ignoring namespaces, which
    // is exactly what Conformica's local-name matching does too; only roxmltree's
    // up-front namespace validation rejects it. So we recover (declare the missing
    // prefixes with placeholders, since the URIs don't matter to us) and flag the
    // malformation, rather than refusing to inspect a package a real LMS would run.
    // `repaired` owns the rewritten XML so `doc` can borrow it.
    let mut undeclared: Vec<String> = Vec::new();
    let repaired = if xml.len() <= MAX_NAMESPACE_RECOVERY_BYTES
        && matches!(parse_xml(xml), Err(roxmltree::Error::UnknownNamespace(..)))
    {
        let (rewritten, found) = declare_missing_namespaces(xml);
        undeclared = found;
        rewritten
    } else {
        None
    };

    // Recovery only adds attributes inside the root start tag, never a line break,
    // so lines in the parsed text are the lines of the file.
    let text = repaired.as_deref().unwrap_or(xml);
    let lines = Lines::new(text);
    let doc = match parse_xml(text) {
        Ok(doc) => doc,
        Err(err) => {
            findings.push(
                Finding::new(
                    RULE_MALFORMED_XML,
                    Severity::Error,
                    format!("imsmanifest.xml is not well-formed XML: {err}"),
                )
                .with_location(manifest_line(Some(lines.of_pos(text, err.pos()))))
                .with_citation(CAM),
            );
            return (None, findings);
        }
    };
    let manifest_el = doc.root_element();
    let root_line = lines.of(manifest_el);
    if !undeclared.is_empty() {
        let list = |ps: &[String]| {
            ps.iter()
                .map(|p| format!("'{p}'"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        // `_xmlns` (the corruption's own marker, when `xmlns:` is mangled to `_xmlns:`)
        // is recovery noise, not undeclared content — drop it before classifying or
        // naming prefixes, or the very `_xmlns:` defect this rule targets would be
        // mis-classified as foreign.
        let content: Vec<String> = undeclared
            .iter()
            .filter(|p| !is_xmlns_mangling_artifact(p))
            .cloned()
            .collect();
        let foreign: Vec<String> = content
            .iter()
            .filter(|p| !recovery_is_faithful(p))
            .cloned()
            .collect();
        let named = if content.is_empty() {
            &undeclared
        } else {
            &content
        };
        // Both halves of the defect read the same on the wire: not namespace-well-formed
        // XML, which a strict, schema-validating LMS — and the ADL SCORM Conformance Test
        // Suite — rejects. The split is about whether Conformica can VOUCH for what it
        // recovered. Faithful prefixes (SCORM/CP vocabulary, or standard schema/metadata
        // prefixes whose local names never define SCORM structure): recovery reconstructs
        // exactly what a lenient LMS (SCORM Cloud, Moodle) sees — a Warning. A foreign
        // prefix: recovery discarded the URI and matched by local name, so an element
        // could be foreign content wearing a SCORM-shaped name — Conformica can't certify
        // it (VAL-UNDECLARED-NS-FOREIGN → Indeterminate).
        let finding = if foreign.is_empty() {
            Finding::new(
                RULE_UNDECLARED_NS,
                Severity::Warning,
                format!(
                    "namespace prefix(es) {} are used in imsmanifest.xml but never declared — \
                     the xmlns declarations are malformed (a known authoring-tool defect, e.g. \
                     `_xmlns:` instead of `xmlns:`). This is not namespace-well-formed XML, so a \
                     strict, schema-validating LMS — and the ADL SCORM Conformance Test Suite — \
                     rejects the package. These are standard SCORM / schema-metadata prefixes, so \
                     Conformica matched the affected elements by local name (as lenient LMSs like \
                     SCORM Cloud and Moodle do, which run and track the package normally) and \
                     inspected it fully. Fix the xmlns declarations on <manifest> before deploying \
                     to a strict LMS.",
                    list(named)
                ),
            )
        } else {
            Finding::new(
                RULE_UNDECLARED_NS_FOREIGN,
                Severity::Warning,
                format!(
                    "namespace prefix(es) {} are used in imsmanifest.xml but never declared, and \
                     {} not a known SCORM/CP or standard schema/metadata prefix. This is not \
                     namespace-well-formed XML, so a strict LMS and the ADL Conformance Test Suite \
                     reject the package. Conformica recovered by local name so the tree could be \
                     built, but because the undeclared namespace was discarded it cannot confirm \
                     these elements are the SCORM elements they resemble rather than foreign \
                     content — so it does not certify what it inspected here (Indeterminate).",
                    list(named),
                    if foreign.len() == 1 {
                        format!("{} is", list(&foreign))
                    } else {
                        format!("{} are", list(&foreign))
                    }
                ),
            )
        };
        // The fix goes in the declarations on the root start tag.
        findings.push(
            finding
                .with_location(manifest_line(root_line))
                .with_citation(CAM),
        );
    }

    if !local_eq(manifest_el.tag_name().name(), "manifest") {
        findings.push(
            Finding::new(
                RULE_NO_MANIFEST,
                Severity::Error,
                format!(
                    "root element is <{}>, expected <manifest>",
                    manifest_el.tag_name().name()
                ),
            )
            .with_location(manifest_line(root_line))
            .with_citation(CAM),
        );
        return (None, findings);
    }

    let manifest_base = xml_base(manifest_el);

    // Resources first so items can resolve their launch URLs against them.
    let mut resources = Vec::new();
    if let Some(resources_el) = first_child(manifest_el, "resources") {
        let resources_base = xml_base(resources_el);
        for res_el in children(resources_el, "resource") {
            resources.push(parse_resource(
                res_el,
                manifest_base.as_deref(),
                resources_base.as_deref(),
                &lines,
            ));
        }
    }

    let organizations_el = first_child(manifest_el, "organizations");
    let organizations_present = organizations_el.is_some();
    let mut organizations = Vec::new();
    let mut default_organization = None;
    if let Some(orgs_el) = organizations_el {
        default_organization = id_attr(orgs_el, "default");
        for org_el in children(orgs_el, "organization") {
            organizations.push(parse_organization(org_el, &resources, &lines));
        }
    }

    let manifest = Manifest {
        identifier: id_attr(manifest_el, "identifier"),
        version: crate::ingest::detect_scorm_version(xml),
        default_organization,
        organizations,
        resources,
        line: root_line,
        organizations_line: organizations_el.and_then(|el| lines.of(el)),
    };
    findings.extend(validate(&manifest, organizations_present));
    (Some(manifest), findings)
}

/// A launchable unit plus the manifest-derived values used to initialize the CMI
/// for it (FR-LCH-03 / S12-05 / S20-05).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LaunchTarget {
    /// The item identifier this launch corresponds to — the key the flow navigation
    /// model uses to place the launch in tree order (FR-S20-07) and answer
    /// `adl.nav.request_valid.*` (FR-S20-06).
    pub identifier: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mastery_score: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_from_lms: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion_threshold: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scaled_passing_score: Option<String>,
}

impl LaunchTarget {
    /// The launch target for a launchable item, or `None` for a container item.
    /// Crate-visible so the flow navigation model (`flow.rs`) can build it.
    pub(crate) fn of(item: &Item) -> Option<Self> {
        Some(Self {
            identifier: item.identifier.clone(),
            url: item.launch_url.clone()?,
            mastery_score: item.mastery_score.clone(),
            data_from_lms: item.data_from_lms.clone(),
            completion_threshold: item.completion_threshold.clone(),
            scaled_passing_score: item.scaled_passing_score.clone(),
        })
    }
}

/// The default launchable unit (FR-LCH-03): the first launchable item
/// (depth-first) of the default organization, falling back to the first
/// organization. `None` when nothing in the tree is launchable.
pub fn default_launch(manifest: &Manifest) -> Option<LaunchTarget> {
    let org = manifest
        .default_organization
        .as_deref()
        .and_then(|id| manifest.organizations.iter().find(|o| o.identifier == id))
        .or_else(|| manifest.organizations.first())?;
    first_launchable(&org.items).and_then(LaunchTarget::of)
}

fn first_launchable(items: &[Item]) -> Option<&Item> {
    for item in items {
        if item.launch_url.is_some() {
            return Some(item);
        }
        if let Some(found) = first_launchable(&item.items) {
            return Some(found);
        }
    }
    None
}

/// Whether every item with this identifier launches a resource declared as an asset, which
/// has no SCORM session. An unknown item or an undeclared type is not: it may be a SCO.
pub fn is_asset(manifest: &Manifest, item: &str) -> bool {
    fn refs<'a>(items: &'a [Item], id: &str, out: &mut Vec<Option<&'a str>>) {
        for i in items {
            if i.identifier == id && i.launch_url.is_some() {
                out.push(i.identifierref.as_deref());
            }
            refs(&i.items, id, out);
        }
    }
    let mut found = Vec::new();
    for org in &manifest.organizations {
        refs(&org.items, item, &mut found);
    }
    let asset = |r: &Option<&str>| {
        manifest.resources.iter().any(|res| {
            Some(res.identifier.as_str()) == *r && res.scorm_type == Some(ScormType::Asset)
        })
    };
    !found.is_empty() && found.iter().all(asset)
}

/// Whether the package declares IMS Simple Sequencing on any item (FR-S20-08).
/// Phase 1 does not *execute* sequencing, so a package that declares it earns an
/// honest "not exercised" coverage notice rather than a sequencing verdict.
pub fn declares_sequencing(manifest: &Manifest) -> bool {
    fn any(items: &[Item]) -> bool {
        items
            .iter()
            .any(|i| i.sequencing.is_some() || any(&i.items))
    }
    manifest.organizations.iter().any(|o| any(&o.items))
}

/// Structural validation over the parsed tree, emitted in a fixed, stable order
/// so findings are byte-reproducible (FR-VAL-07). Never aborts early.
fn validate(manifest: &Manifest, organizations_present: bool) -> Vec<Finding> {
    let mut findings = Vec::new();

    if !organizations_present {
        // Something missing has no line of its own: point at the element it
        // belongs in, where the author adds it.
        findings.push(structural(
            RULE_MISSING_ORGANIZATIONS,
            "manifest has no <organizations> element".to_string(),
            manifest.line,
        ));
    }

    // Required identifiers (CAM: identifier is required on organization, item,
    // and resource). Walked in tree order so output stays stable (FR-VAL-07).
    for org in &manifest.organizations {
        if org.identifier.is_empty() {
            findings.push(structural(
                RULE_MISSING_IDENTIFIER,
                "an <organization> is missing its required identifier".to_string(),
                org.line,
            ));
        }
        missing_item_identifiers(&org.items, &mut findings);
    }
    for res in &manifest.resources {
        if res.identifier.is_empty() {
            let detail = res
                .href
                .as_deref()
                .map(|h| format!(" (href '{h}')"))
                .unwrap_or_default();
            findings.push(structural(
                RULE_MISSING_IDENTIFIER,
                format!("a <resource>{detail} is missing its required identifier"),
                res.line,
            ));
        }
    }

    // organizations@default must resolve to an existing <organization>.
    if let Some(default) = manifest
        .default_organization
        .as_deref()
        .filter(|d| !d.is_empty())
    {
        if !manifest
            .organizations
            .iter()
            .any(|o| o.identifier == default)
        {
            findings.push(structural(
                RULE_DANGLING_DEFAULT_ORG,
                format!("organizations default=\"{default}\" names no <organization>"),
                manifest.organizations_line,
            ));
        }
    }

    // Duplicate identifiers — organizations, items, and resources share one
    // identifier namespace. BTreeMap keeps the reported order stable.
    let mut ids: Vec<(&str, Option<u32>)> = Vec::new();
    for org in &manifest.organizations {
        ids.push((&org.identifier, org.line));
        collect_item_ids(&org.items, &mut ids);
    }
    for res in &manifest.resources {
        ids.push((&res.identifier, res.line));
    }
    let mut uses: BTreeMap<&str, Vec<Option<u32>>> = BTreeMap::new();
    for (id, line) in ids {
        if !id.is_empty() {
            uses.entry(id).or_default().push(line);
        }
    }
    for (id, mut lines) in uses {
        let count = lines.len();
        if count > 1 {
            // Lines in file order; the finding points at the second use, the first
            // one that breaks uniqueness, and the message names every use.
            lines.sort();
            let known: Vec<String> = lines.iter().flatten().map(u32::to_string).collect();
            let on = if known.len() == count {
                format!(" (lines {})", known.join(", "))
            } else {
                String::new()
            };
            findings.push(
                structural(
                    RULE_DUPLICATE_IDENTIFIER,
                    format!(
                        "identifier '{id}' is used {count} times{on}; identifiers must be unique"
                    ),
                    lines[1],
                )
                .with_node(id),
            );
        }
    }

    // Dangling identifierref / missing href, walked in tree order.
    for org in &manifest.organizations {
        validate_items(&org.items, &manifest.resources, &mut findings);
    }

    findings
}

fn structural(rule: &str, message: String, line: Option<u32>) -> Finding {
    Finding::new(rule, Severity::Error, message)
        .with_location(manifest_line(line))
        .with_citation(CAM)
}

/// A location in `imsmanifest.xml`: at `line` when known, else the whole file.
fn manifest_line(line: Option<u32>) -> Location {
    match line {
        Some(line) => Location::line("imsmanifest.xml", line),
        None => Location::file("imsmanifest.xml"),
    }
}

fn collect_item_ids<'a>(items: &'a [Item], out: &mut Vec<(&'a str, Option<u32>)>) {
    for item in items {
        out.push((&item.identifier, item.line));
        collect_item_ids(&item.items, out);
    }
}

fn missing_item_identifiers(items: &[Item], findings: &mut Vec<Finding>) {
    for item in items {
        if item.identifier.is_empty() {
            let detail = item
                .title
                .as_deref()
                .map(|t| format!(" (title '{t}')"))
                .unwrap_or_default();
            findings.push(structural(
                RULE_MISSING_IDENTIFIER,
                format!("an <item>{detail} is missing its required identifier"),
                item.line,
            ));
        }
        missing_item_identifiers(&item.items, findings);
    }
}

fn validate_items(items: &[Item], resources: &[Resource], findings: &mut Vec<Finding>) {
    for item in items {
        if let Some(ref_id) = &item.identifierref {
            match resources.iter().find(|r| &r.identifier == ref_id) {
                None => findings.push(
                    structural(
                        RULE_DANGLING_IDENTIFIERREF,
                        format!(
                            "item '{}' references resource '{ref_id}', which does not exist",
                            item.identifier
                        ),
                        item.line,
                    )
                    .with_node(item.identifier.as_str()),
                ),
                Some(res) if res.href.is_none() => findings.push(
                    structural(
                        RULE_MISSING_HREF,
                        format!(
                            "item '{}' is launchable but resource '{ref_id}' has no href",
                            item.identifier
                        ),
                        // The href belongs on the resource.
                        res.line,
                    )
                    .with_node(item.identifier.as_str()),
                ),
                _ => {}
            }
        }
        validate_items(&item.items, resources, findings);
    }
}

/// File-inventory check (FR-VAL-02): every resource `href` and `<file href>` is
/// checked against the extracted package — missing files are errors (naming the
/// resource and path), files present but unreferenced are info. Emitted in a
/// stable order (FR-VAL-07). Needs the extracted package root, so it runs
/// separately from [`parse`].
pub fn check_file_inventory(manifest: &Manifest, root: &Path) -> Vec<Finding> {
    let mut findings = Vec::new();

    // On-disk inventory, normalized to forward slashes and sorted for stable,
    // OS-independent output. Presence is decided by exact-byte membership in this
    // set — never a filesystem stat — so the verdict can't flip on a
    // case-insensitive filesystem and an attacker-controlled href can't probe the
    // host filesystem (Prime Directives 1, 3, and 4 / FR-VAL-07).
    let mut on_disk_vec = Vec::new();
    collect_files(root, root, &mut on_disk_vec);
    on_disk_vec.sort();
    let on_disk: BTreeSet<String> = on_disk_vec.iter().cloned().collect();

    let mut referenced: BTreeSet<String> = BTreeSet::new();
    for res in &manifest.resources {
        // Each reference with the manifest line it is written on: the resource's
        // own href on the <resource> line, each <file href> on its own line.
        let mut paths: Vec<(&str, Option<u32>)> = Vec::new();
        if let Some(href) = res.href.as_deref() {
            paths.push((href, res.line));
        }
        for (i, file) in res.files.iter().enumerate() {
            paths.push((file, res.file_lines.get(i).copied().flatten()));
        }
        for (path, line) in paths {
            match classify_ref(res.xml_base.as_deref(), path) {
                // Empty, or a remote/external URL — neither names a package file.
                RefKind::Empty | RefKind::External => {}
                RefKind::Outside(shown) => {
                    // Points outside the package — reported missing, never statted.
                    findings.push(missing_file(&res.identifier, &shown, line));
                }
                RefKind::Local(rel) => {
                    if !on_disk.contains(&rel) {
                        findings.push(missing_file(&res.identifier, &rel, line));
                    }
                    referenced.insert(rel);
                }
            }
        }
    }

    for rel in &on_disk_vec {
        if rel == "imsmanifest.xml" || referenced.contains(rel) {
            continue;
        }
        findings.push(
            Finding::new(
                RULE_UNREFERENCED_FILE,
                Severity::Info,
                format!("file '{rel}' is present but not referenced by the manifest"),
            )
            .with_location(Location::file(rel.clone())),
        );
    }

    findings
}

/// A missing file has no place of its own in the package, so the finding points at
/// the manifest line that references it; the message names the missing path.
fn missing_file(resource_id: &str, shown: &str, line: Option<u32>) -> Finding {
    Finding::new(
        RULE_MISSING_FILE,
        Severity::Error,
        format!("resource '{resource_id}' references '{shown}', which is not in the package"),
    )
    .with_location(manifest_line(line))
    .with_citation(CAM)
    .with_node(resource_id)
}

/// How a resource/`<file>` reference resolves relative to the package root.
enum RefKind {
    /// Empty after stripping query/fragment and canonicalization.
    Empty,
    /// A web URL (`http(s)://…` or protocol-relative `//…`) — legal external
    /// content that lives outside the package, so it is not inventoried.
    External,
    /// Absolute, drive/UNC-rooted, carrying a non-web scheme (`file:`…), or
    /// `..`-escaping above the root — points outside the package.
    Outside(String),
    /// A safe, canonical, package-relative, forward-slash path.
    Local(String),
}

/// Classify a reference for the file inventory without ever touching the
/// filesystem. An absolute/remote/scheme href ignores `xml:base` (RFC 3986); a
/// relative reference is resolved against the base and canonicalized so it
/// matches the on-disk inventory byte-for-byte.
fn classify_ref(base: Option<&str>, href: &str) -> RefKind {
    let href = href.split(['?', '#']).next().unwrap_or(href).trim();
    if href.is_empty() {
        return RefKind::Empty;
    }
    // Web URLs are legal external content; anything else that is absolute,
    // drive/UNC-rooted, or carries a URI scheme points outside the package.
    if is_web_url(href) {
        return RefKind::External;
    }
    if is_rooted(href) || has_scheme(href) {
        return RefKind::Outside(href.replace('\\', "/"));
    }
    let norm = join_base(base, href).replace('\\', "/");
    if is_web_url(&norm) {
        return RefKind::External; // the base itself was a web URL
    }
    if is_rooted(&norm) || has_scheme(&norm) {
        return RefKind::Outside(norm);
    }
    match normalize_relative(&norm) {
        None => RefKind::Outside(norm), // a `..` escaped above the package root
        Some(rel) if rel.is_empty() => RefKind::Empty,
        Some(rel) => RefKind::Local(rel),
    }
}

/// Collapse `.` and empty (`//`) segments and resolve in-package `..` in a
/// forward-slash relative path. Returns `None` if a `..` escapes above the root.
fn normalize_relative(path: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            other => out.push(other),
        }
    }
    Some(out.join("/"))
}

/// A web URL: `http(s)://…` (any case) or protocol-relative `//host/…`.
fn is_web_url(s: &str) -> bool {
    if s.starts_with("//") {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Whether `s` begins with an RFC 3986 URI scheme (`scheme:`) — e.g. `file:`,
/// `data:`, or a Windows drive letter (`C:`). A normal relative path never does
/// (its first segment cannot contain `:` before a `/`).
fn has_scheme(s: &str) -> bool {
    match s.bytes().position(|b| b == b':' || b == b'/') {
        Some(i) if i > 0 && s.as_bytes()[i] == b':' => {
            let scheme = &s.as_bytes()[..i];
            scheme[0].is_ascii_alphabetic()
                && scheme
                    .iter()
                    .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        }
        _ => false,
    }
}

/// An absolute path or Windows drive/UNC root (`/x`, `\x`, `C:\…`).
fn is_rooted(s: &str) -> bool {
    let bytes = s.as_bytes();
    s.starts_with('/')
        || s.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

fn join_base(base: Option<&str>, href: &str) -> String {
    match base.filter(|b| !b.is_empty()) {
        Some(base) => {
            let mut path = base.to_string();
            if !path.ends_with('/') {
                path.push('/');
            }
            path.push_str(href);
            path
        }
        None => href.to_string(),
    }
}

fn collect_files(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(base, &path, out);
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn parse_resource(
    el: Node<'_, '_>,
    manifest_base: Option<&str>,
    resources_base: Option<&str>,
    lines: &Lines,
) -> Resource {
    let resource_base = xml_base(el);
    let xml_base = join_bases(&[manifest_base, resources_base, resource_base.as_deref()]);
    let (files, file_lines) = children(el, "file")
        .into_iter()
        .filter_map(|f| attr_no_ns(f, "href").map(|href| (href, lines.of(f))))
        .unzip();
    Resource {
        identifier: id_attr(el, "identifier").unwrap_or_default(),
        kind: attr_no_ns(el, "type"),
        scorm_type: attr(el, "scormtype").as_deref().and_then(parse_scorm_type),
        href: attr_no_ns(el, "href"),
        xml_base,
        files,
        line: lines.of(el),
        file_lines,
    }
}

fn parse_organization(el: Node<'_, '_>, resources: &[Resource], lines: &Lines) -> Organization {
    Organization {
        identifier: id_attr(el, "identifier").unwrap_or_default(),
        title: child_text(el, "title"),
        items: children(el, "item")
            .into_iter()
            .map(|i| parse_item(i, resources, lines))
            .collect(),
        line: lines.of(el),
    }
}

fn parse_item(el: Node<'_, '_>, resources: &[Resource], lines: &Lines) -> Item {
    let identifierref = id_attr(el, "identifierref");
    let parameters = attr_no_ns(el, "parameters");
    let launch_url = identifierref.as_deref().and_then(|ref_id| {
        resources
            .iter()
            .find(|r| r.identifier == ref_id)
            .and_then(|r| {
                r.href.as_deref().map(|href| {
                    build_launch_url(r.xml_base.as_deref(), href, parameters.as_deref())
                })
            })
    });
    Item {
        identifier: id_attr(el, "identifier").unwrap_or_default(),
        title: child_text(el, "title"),
        identifierref,
        parameters,
        launch_url,
        sequencing: parse_sequencing(el),
        mastery_score: child_text(el, "masteryscore"),
        // `datafromlms` (1.2) and `dataFromLMS` (2004) match by local name.
        data_from_lms: child_text(el, "datafromlms"),
        completion_threshold: parse_completion_threshold(el),
        scaled_passing_score: parse_scaled_passing_score(el),
        items: children(el, "item")
            .into_iter()
            .map(|i| parse_item(i, resources, lines))
            .collect(),
        line: lines.of(el),
    }
}

fn parse_sequencing(item_el: Node<'_, '_>) -> Option<Sequencing> {
    let seq = first_child(item_el, "sequencing")?;
    Some(Sequencing {
        control_mode: first_child(seq, "controlmode").map(|cm| ControlMode {
            choice: parse_bool_attr(cm, "choice"),
            flow: parse_bool_attr(cm, "flow"),
            forward_only: parse_bool_attr(cm, "forwardonly"),
        }),
        objective_ids: first_child(seq, "objectives")
            .map(|objectives| {
                children(objectives, "primaryobjective")
                    .into_iter()
                    .chain(children(objectives, "objective"))
                    .filter_map(|o| attr(o, "objectiveid"))
                    .collect()
            })
            .unwrap_or_default(),
        has_limit_conditions: first_child(seq, "limitconditions").is_some(),
        has_rollup_rules: first_child(seq, "rolluprules").is_some(),
        has_sequencing_rules: first_child(seq, "sequencingrules").is_some(),
    })
}

/// Parse an `xs:boolean` attribute. Its lexical space is `{true, false, 1, 0}` — the
/// sequencing control-mode flags and `completedByMeasure`/`satisfiedByMeasure` are all
/// `xs:boolean`, so the numeric literals are accepted alongside the word forms;
/// dropping `="1"` would silently discard a schema-valid seed (FR-S20-05).
fn parse_bool_attr(node: Node<'_, '_>, local: &str) -> Option<bool> {
    match attr(node, local)?.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// The seed for `cmi.completion_threshold` from the launched item's
/// `<adlcp:completionThreshold>` (FR-S20-05), or `None` to leave it uninitialized.
/// Precedence (ADL SCORM 2004 RTE — accept both the 4th-Ed attribute form and the
/// 2nd/3rd-Ed legacy text form, form-based not edition-gated): the
/// `minProgressMeasure` attribute if present (independent of `completedByMeasure`),
/// else non-empty element text, else `1.0` only when `completedByMeasure="true"`.
/// `progressWeight` is rollup-only and never seeds. Only a 0.0–1.0 decimal is
/// returned; an out-of-range or unparseable value yields `None` — never seed a value
/// the runtime would turn into a false `completion_status` (Prime Directive 1).
fn parse_completion_threshold(item_el: Node<'_, '_>) -> Option<String> {
    let ct = first_child(item_el, "completionthreshold")?;
    let value = if let Some(min_progress) = attr(ct, "minprogressmeasure") {
        min_progress.trim().to_string()
    } else if let Some(text) = ct.text().map(str::trim).filter(|s| !s.is_empty()) {
        text.to_string()
    } else if parse_bool_attr(ct, "completedbymeasure") == Some(true) {
        "1.0".to_string()
    } else {
        return None;
    };
    seed_in_range(&value, 0.0, 1.0)
}

/// The seed for `cmi.scaled_passing_score` from the launched item's primary
/// objective (FR-S20-05; ADL RTE §4.2.22.1), or `None`. The
/// `<imsss:minNormalizedMeasure>` of `sequencing/objectives/primaryObjective`, but
/// **only when** that objective's `satisfiedByMeasure="true"`; a `true` gate with no
/// measure defaults to `1.0`. Non-primary `<imsss:objective>` never feed it. Only a
/// −1.0–1.0 decimal is returned; else `None`.
fn parse_scaled_passing_score(item_el: Node<'_, '_>) -> Option<String> {
    let primary = first_child(item_el, "sequencing")
        .and_then(|s| first_child(s, "objectives"))
        .and_then(|o| first_child(o, "primaryobjective"))?;
    if parse_bool_attr(primary, "satisfiedbymeasure") != Some(true) {
        return None;
    }
    let value = child_text(primary, "minnormalizedmeasure").unwrap_or_else(|| "1.0".to_string());
    seed_in_range(&value, -1.0, 1.0)
}

/// A manifest measure becomes a CMI seed only if it parses to a decimal within the
/// element's inclusive range; otherwise `None` (`NaN`/infinities fail the range test
/// and are rejected). The returned string is one the host's read-only setter
/// (`scorm-again`) actually accepts: that setter re-validates with a stricter lexical
/// regex than `f64::parse` — it requires a leading integer digit, forbids a leading
/// `+`, a bare trailing `.`, an exponent, and caps the digits. So a value the manifest
/// already wrote in that shape is preserved verbatim (e.g. `"0.8"`, not `"0.8000000"`),
/// and a spec-valid-but-non-canonical `xs:decimal` (`".5"`, `"+0.6"`, `"1."`, or an
/// over-precise/zero-padded form) is re-emitted in canonical decimal so it is still
/// SEEDED rather than silently thrown away at the host. Either way Rust never forwards
/// a value the host would reject and drop (FR-S20-05; Prime Directive 1).
fn seed_in_range(value: &str, lo: f64, hi: f64) -> Option<String> {
    let parsed: f64 = value.parse().ok()?;
    if !(parsed >= lo && parsed <= hi) {
        return None;
    }
    if is_scorm_decimal(value) {
        Some(value.to_string())
    } else {
        // Rust's f64 `Display` is the shortest round-tripping decimal with no exponent;
        // for a value bounded to [-1, 1] that is ≤1 integer digit and ≤17 fraction
        // digits — inside scorm-again's 10/18 caps — so the canonical form always
        // satisfies `is_scorm_decimal`.
        Some(parsed.to_string())
    }
}

/// Whether `s` matches the lexical shape `scorm-again`'s 2004 real-type setters accept:
/// `^-?[0-9]{1,10}(\.[0-9]{1,18})?$` — a mandatory leading integer digit (no leading
/// `+` or `.`), an optional fraction of 1–18 digits (no bare trailing `.`), no
/// exponent. Checked directly so no regex dependency is pulled in.
fn is_scorm_decimal(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (int_part, frac_part) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s, None),
    };
    let digits = |part: &str, max: usize| {
        (1..=max).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
    };
    digits(int_part, 10) && frac_part.is_none_or(|f| digits(f, 18))
}

fn build_launch_url(base: Option<&str>, href: &str, parameters: Option<&str>) -> String {
    let mut url = String::new();
    // An absolute/remote/scheme href ignores xml:base (RFC 3986); test the href
    // without its query/fragment, the same way the file inventory classifies it.
    let probe = href.split(['?', '#']).next().unwrap_or(href);
    if !is_web_url(probe) && !is_rooted(probe) && !has_scheme(probe) {
        if let Some(base) = base.filter(|b| !b.is_empty()) {
            url.push_str(base);
            if !url.ends_with('/') {
                url.push('/');
            }
        }
    }
    url.push_str(href);
    if let Some(parameters) = parameters {
        // CAM: item parameters carry their own leading `?`/`&`.
        url.push_str(parameters);
    }
    url
}

/// `None` for any other value: a mistyped SCO must not pass for an asset, which isn't
/// expected to make SCORM calls.
fn parse_scorm_type(value: &str) -> Option<ScormType> {
    if value.eq_ignore_ascii_case("sco") {
        Some(ScormType::Sco)
    } else if value.eq_ignore_ascii_case("asset") {
        Some(ScormType::Asset)
    } else {
        None
    }
}

fn join_bases(bases: &[Option<&str>]) -> Option<String> {
    let parts: Vec<&str> = bases
        .iter()
        .flatten()
        .copied()
        .filter(|b| !b.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let mut joined = String::new();
    for part in parts {
        if !joined.is_empty() && !joined.ends_with('/') {
            joined.push('/');
        }
        joined.push_str(part);
    }
    Some(joined)
}

/// Where each line of the parsed manifest text starts, so a byte offset maps to the
/// 1-based line an editor shows. `\r\n`, `\r` and `\n` each end a line (XML 1.0
/// §2.11 treats all three as one line break), so a manifest saved with any line
/// ending gets the same numbers, and UTF-16 ones too, since they are decoded first.
/// Built once per parse in one pass; each lookup is a binary search, so numbering
/// every node of a huge manifest stays linear (Prime Directive 2).
struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => starts.push(i + 1),
                b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                    i += 1;
                    starts.push(i + 1);
                }
                b'\r' => starts.push(i + 1),
                _ => {}
            }
            i += 1;
        }
        Self { starts }
    }

    /// The 1-based line holding byte `offset`.
    fn at(&self, offset: usize) -> u32 {
        let line = self.starts.partition_point(|&start| start <= offset);
        u32::try_from(line).unwrap_or(u32::MAX)
    }

    /// The line of a node's start tag. Always known; `Option` for the structs.
    fn of(&self, node: Node<'_, '_>) -> Option<u32> {
        Some(self.at(node.range().start))
    }

    /// The line of a parse-error position. roxmltree counts rows by `\n` alone, so
    /// turn its row and column back into a byte offset first; then a file with
    /// `\r` line endings still gets the line an editor shows.
    fn of_pos(&self, text: &str, pos: roxmltree::TextPos) -> u32 {
        let mut row_start = 0;
        for _ in 1..pos.row {
            match text[row_start..].find('\n') {
                Some(i) => row_start += i + 1,
                None => break,
            }
        }
        let col: usize = text[row_start..]
            .chars()
            .take(pos.col.saturating_sub(1) as usize)
            .map(char::len_utf8)
            .sum();
        self.at(row_start + col)
    }
}

/// Maximum element-nesting depth in the raw XML, computed in a single linear,
/// non-recursive pass. Comments, CDATA, processing instructions/declarations, and
/// self-closing tags don't add depth; a `>` inside a quoted attribute value is
/// skipped so it can't end a tag early. Used to reject pathological input before
/// roxmltree (whose parse/drop recurses) ever sees it (Prime Directive 2).
fn max_element_depth(xml: &str) -> usize {
    let bytes = xml.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut depth: usize = 0;
    let mut max: usize = 0;
    while i < n {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if xml[i..].starts_with("<!--") {
            i = xml[i..].find("-->").map(|e| i + e + 3).unwrap_or(n);
            continue;
        }
        if xml[i..].starts_with("<![CDATA[") {
            i = xml[i..].find("]]>").map(|e| i + e + 3).unwrap_or(n);
            continue;
        }
        if xml[i..].starts_with("<!") || xml[i..].starts_with("<?") {
            // DOCTYPE / processing instruction / declaration — skip to '>'.
            i = xml[i..].find('>').map(|e| i + e + 1).unwrap_or(n);
            continue;
        }
        let closing = bytes.get(i + 1) == Some(&b'/');
        // Find the tag's closing '>', ignoring any '>' inside a quoted value.
        let mut j = i + 1;
        let mut quote = 0u8;
        while j < n {
            let c = bytes[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let self_closing = j > i + 1 && bytes[j - 1] == b'/';
        if closing {
            depth = depth.saturating_sub(1);
        } else if !self_closing {
            depth += 1;
            max = max.max(depth);
            if max > MAX_ELEMENT_DEPTH {
                return max; // already over the limit — stop scanning
            }
        }
        i = if j < n { j + 1 } else { n };
    }
    max
}

fn local_eq(name: &str, local: &str) -> bool {
    name.eq_ignore_ascii_case(local)
}

/// Value of the first attribute matching `local` (by local name, ignoring
/// namespace prefix and ASCII case — so `adlcp:scormtype`/`scormType` both hit).
fn attr(node: Node<'_, '_>, local: &str) -> Option<String> {
    node.attributes()
        .find(|a| local_eq(a.name(), local))
        .map(|a| a.value().to_string())
}

/// Like [`attr`] but only matches an attribute in NO namespace. Used for the
/// Content-Packaging attributes (`identifier`, `identifierref`, `href`, `type`,
/// `parameters`, `default`) so a prefixed homonym (`foo:identifier`) or an
/// `xsi:type` can't shadow the real CP attribute (Prime Directive 1).
fn attr_no_ns(node: Node<'_, '_>, local: &str) -> Option<String> {
    node.attributes()
        .find(|a| a.namespace().is_none() && local_eq(a.name(), local))
        .map(|a| a.value().to_string())
}

/// Like [`attr_no_ns`] but trims surrounding whitespace and treats an
/// all-whitespace value as absent. For ID/IDREF-typed attributes (`identifier`,
/// `identifierref`, `default`), which carry no edge/internal whitespace in the
/// CP schema — so `" o "` and `"o"` compare equal (Prime Directive 1 / FR-VAL-07).
fn id_attr(node: Node<'_, '_>, local: &str) -> Option<String> {
    attr_no_ns(node, local)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Value of `xml:base`, matched only in the XML namespace so a no-namespace or
/// foreign-prefixed `base` homonym can't shadow it (Prime Directive 1).
fn xml_base(node: Node<'_, '_>) -> Option<String> {
    node.attributes()
        .find(|a| a.namespace() == Some(XML_NS) && local_eq(a.name(), "base"))
        .map(|a| a.value().to_string())
}

fn child_text(node: Node<'_, '_>, local: &str) -> Option<String> {
    first_child(node, local)
        .and_then(|n| n.text().map(|t| t.trim().to_string()))
        .filter(|s| !s.is_empty())
}

fn children<'a, 'i>(node: Node<'a, 'i>, local: &str) -> Vec<Node<'a, 'i>> {
    node.children()
        .filter(|n| n.is_element() && local_eq(n.tag_name().name(), local))
        .collect()
}

fn first_child<'a, 'i>(node: Node<'a, 'i>, local: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|n| n.is_element() && local_eq(n.tag_name().name(), local))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_12() -> String {
        std::fs::read_to_string(
            crate::testsupport::fixtures_root().join("scorm12/minimal/imsmanifest.xml"),
        )
        .unwrap()
    }

    fn minimal_2004() -> String {
        std::fs::read_to_string(
            crate::testsupport::fixtures_root().join("scorm2004/minimal/imsmanifest.xml"),
        )
        .unwrap()
    }

    #[test]
    fn clean_scorm_2004_manifest_has_no_error_findings() {
        // A clean 2004 package produces zero error
        // findings (mirror of the 1.2 coverage), and exercises the 2004 paths
        // (edition detection, adlcp:scormType, imsss:sequencing).
        let root = crate::testsupport::fixtures_root().join("scorm2004/minimal");
        let (manifest, mut findings) = parse(&minimal_2004());
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "clean 2004 package has error findings: {findings:?}"
        );
        assert!(
            !findings.iter().any(|f| f.rule_id == RULE_UNREFERENCED_FILE),
            "clean 2004 package has stray files: {findings:?}"
        );
        assert_eq!(
            manifest.version,
            ScormVersion::V2004 {
                edition: Some("4th Edition".into())
            }
        );
        assert_eq!(manifest.resources[0].scorm_type, Some(ScormType::Sco));
        assert!(manifest.organizations[0].items[0].sequencing.is_some());
    }

    #[test]
    fn missing_referenced_file_is_an_error_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations><organization identifier="o">
            <item identifier="i" identifierref="r"><title>I</title></item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormtype="sco" href="index.html">
            <file href="index.html"/><file href="lesson.js"/>
          </resource></resources>
        </manifest>"#;
        std::fs::write(dir.path().join("index.html"), "<html/>").unwrap();
        // lesson.js intentionally absent
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());

        let finding = findings
            .iter()
            .find(|f| f.rule_id == RULE_MISSING_FILE)
            .unwrap();
        assert!(finding.message.contains("lesson.js"));
        // The missing file has no place in the package; the finding points at the
        // manifest line that references it.
        assert_eq!(
            finding.location,
            Some(Location::line("imsmanifest.xml", 6)),
            "the <file href=\"lesson.js\"/> line"
        );
        // present file is not flagged missing
        assert!(!findings
            .iter()
            .any(|f| f.rule_id == RULE_MISSING_FILE && f.message.contains("index.html")));
    }

    #[test]
    fn unreferenced_file_is_info() {
        let dir = tempfile::tempdir().unwrap();
        let xml = r#"<manifest><organizations/><resources>
          <resource identifier="r" href="index.html"><file href="index.html"/></resource>
        </resources></manifest>"#;
        std::fs::write(dir.path().join("index.html"), "x").unwrap();
        std::fs::write(dir.path().join("stray.txt"), "x").unwrap();
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());

        let finding = findings
            .iter()
            .find(|f| f.rule_id == RULE_UNREFERENCED_FILE)
            .unwrap();
        assert_eq!(finding.severity, Severity::Info);
        assert!(finding.message.contains("stray.txt"));
    }

    #[test]
    fn clean_package_has_no_inventory_findings() {
        let root = crate::testsupport::fixtures_root().join("scorm12/minimal");
        let (manifest, _) = parse(&minimal_12());
        let findings = check_file_inventory(&manifest.unwrap(), &root);
        assert!(findings.is_empty(), "unexpected findings: {findings:?}");
    }

    #[test]
    fn parses_minimal_scorm_12_tree_with_launch_url() {
        let (manifest, findings) = parse(&minimal_12());
        assert!(findings.is_empty(), "clean manifest has no findings");
        let manifest = manifest.unwrap();

        assert_eq!(manifest.version, ScormVersion::V12);
        assert_eq!(manifest.default_organization.as_deref(), Some("org-1"));
        assert_eq!(manifest.organizations.len(), 1);

        let org = &manifest.organizations[0];
        assert_eq!(
            org.title.as_deref(),
            Some("Conformica Minimal SCORM 1.2 Course")
        );
        assert_eq!(org.items.len(), 1);
        let item = &org.items[0];
        assert_eq!(item.identifierref.as_deref(), Some("res-1"));
        assert_eq!(item.launch_url.as_deref(), Some("index.html"));

        assert_eq!(manifest.resources.len(), 1);
        let res = &manifest.resources[0];
        assert_eq!(res.scorm_type, Some(ScormType::Sco));
        assert_eq!(res.href.as_deref(), Some("index.html"));
        assert_eq!(res.files, vec!["index.html".to_string()]);
    }

    #[test]
    fn builds_launch_url_from_xml_base_and_parameters() {
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations default="o">
            <organization identifier="o"><title>T</title>
              <item identifier="i" identifierref="r" parameters="?p=1"><title>Item</title></item>
            </organization>
          </organizations>
          <resources xml:base="content/">
            <resource identifier="r" type="webcontent" adlcp:scormtype="sco" href="start.html" xml:base="lesson1/">
              <file href="start.html"/>
            </resource>
          </resources>
        </manifest>"#;
        let (manifest, findings) = parse(xml);
        assert!(findings.is_empty());
        let item = &manifest.unwrap().organizations[0].items[0];
        assert_eq!(
            item.launch_url.as_deref(),
            Some("content/lesson1/start.html?p=1")
        );
    }

    #[test]
    fn missing_organizations_is_a_finding() {
        let (_, findings) = parse(r#"<manifest><resources/></manifest>"#);
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_MISSING_ORGANIZATIONS));
    }

    #[test]
    fn dangling_identifierref_is_a_finding() {
        let xml = r#"<manifest>
          <organizations><organization identifier="o">
            <item identifier="i" identifierref="nope"><title>I</title></item>
          </organization></organizations>
          <resources><resource identifier="r" href="a.html"/></resources>
        </manifest>"#;
        let (_, findings) = parse(xml);
        let finding = findings
            .iter()
            .find(|f| f.rule_id == RULE_DANGLING_IDENTIFIERREF)
            .unwrap();
        assert!(finding.message.contains("nope"));
    }

    #[test]
    fn launchable_item_with_no_href_is_a_finding() {
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations><organization identifier="o">
            <item identifier="i" identifierref="r"><title>I</title></item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormtype="sco"/></resources>
        </manifest>"#;
        let (_, findings) = parse(xml);
        assert!(findings.iter().any(|f| f.rule_id == RULE_MISSING_HREF));
    }

    #[test]
    fn duplicate_identifier_is_a_finding() {
        let xml = r#"<manifest>
          <organizations><organization identifier="dup">
            <item identifier="dup"><title>I</title></item>
          </organization></organizations>
          <resources/>
        </manifest>"#;
        let (_, findings) = parse(xml);
        let finding = findings
            .iter()
            .find(|f| f.rule_id == RULE_DUPLICATE_IDENTIFIER)
            .unwrap();
        assert!(finding.message.contains("dup"));
    }

    #[test]
    fn validation_is_one_pass_collecting_multiple_findings() {
        // A duplicate id AND a dangling ref in the same manifest → both reported.
        let xml = r#"<manifest>
          <organizations><organization identifier="x">
            <item identifier="x" identifierref="ghost"><title>I</title></item>
          </organization></organizations>
          <resources/>
        </manifest>"#;
        let (_, findings) = parse(xml);
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_DUPLICATE_IDENTIFIER));
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_DANGLING_IDENTIFIERREF));
    }

    #[test]
    fn parses_sequencing_attached_to_item() {
        let xml = r#"<manifest xmlns:imsss="x">
          <organizations><organization identifier="o">
            <item identifier="i" identifierref="r"><title>I</title>
              <imsss:sequencing>
                <imsss:controlMode choice="true" flow="true" forwardOnly="false"/>
                <imsss:objectives>
                  <imsss:primaryObjective objectiveID="obj-main"/>
                  <imsss:objective objectiveID="obj-2"/>
                </imsss:objectives>
                <imsss:limitConditions attemptLimit="3"/>
              </imsss:sequencing>
            </item>
          </organization></organizations>
          <resources><resource identifier="r" href="a.html"/></resources>
        </manifest>"#;
        let (manifest, _) = parse(xml);
        let item = &manifest.unwrap().organizations[0].items[0];
        let seq = item.sequencing.as_ref().expect("sequencing parsed");
        let cm = seq.control_mode.as_ref().unwrap();
        assert_eq!(cm.choice, Some(true));
        assert_eq!(cm.flow, Some(true));
        assert_eq!(cm.forward_only, Some(false));
        assert_eq!(
            seq.objective_ids,
            vec!["obj-main".to_string(), "obj-2".to_string()]
        );
        assert!(seq.has_limit_conditions);
        assert!(!seq.has_rollup_rules);
    }

    #[test]
    fn item_without_sequencing_has_none() {
        let xml = r#"<manifest><organizations><organization identifier="o">
          <item identifier="i"><title>I</title></item>
        </organization></organizations><resources/></manifest>"#;
        let (manifest, _) = parse(xml);
        assert!(manifest.unwrap().organizations[0].items[0]
            .sequencing
            .is_none());
    }

    #[test]
    fn declares_sequencing_detects_an_item_with_sequencing() {
        // FR-S20-08: a package with <imsss:sequencing> on any (possibly nested) item.
        let with = r#"<manifest xmlns:imsss="x"><organizations><organization identifier="o">
          <item identifier="p"><title>P</title>
            <item identifier="c" identifierref="r"><title>C</title>
              <imsss:sequencing><imsss:controlMode flow="true"/></imsss:sequencing>
            </item>
          </item>
        </organization></organizations>
        <resources><resource identifier="r" href="a.html"/></resources></manifest>"#;
        assert!(declares_sequencing(&parse(with).0.unwrap()));

        let without = r#"<manifest><organizations><organization identifier="o">
          <item identifier="i"><title>I</title></item>
        </organization></organizations><resources/></manifest>"#;
        assert!(!declares_sequencing(&parse(without).0.unwrap()));
    }

    #[test]
    fn malformed_xml_is_a_finding_not_a_panic() {
        let (manifest, findings) = parse("<manifest><organizations></manifest>");
        assert!(manifest.is_none());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_MALFORMED_XML);
        assert_eq!(findings[0].severity, Severity::Error);
    }

    #[test]
    fn only_items_that_launch_a_declared_asset_are_assets() {
        let m = parse(
            r#"<manifest identifier="m"><organizations><organization identifier="o">
              <item identifier="sco" identifierref="s"><title>S</title></item>
              <item identifier="part"><title>P</title>
                <item identifier="asset" identifierref="a"><title>A</title></item></item>
              <item identifier="undeclared" identifierref="u"><title>U</title></item>
              <item identifier="mistyped" identifierref="x"><title>X</title></item>
              <item identifier="twice" identifierref="a"><title>T</title></item>
              <item identifier="twice" identifierref="s"><title>T</title></item>
            </organization></organizations><resources>
              <resource identifier="s" scormtype="sco" href="s.html"/>
              <resource identifier="a" scormtype="asset" href="a.html"/>
              <resource identifier="u" href="u.html"/>
              <resource identifier="x" scormtype="sco " href="x.html"/>
            </resources></manifest>"#,
        )
        .0
        .unwrap();
        assert!(is_asset(&m, "asset"));
        for item in ["sco", "part", "undeclared", "mistyped", "twice", "missing"] {
            assert!(!is_asset(&m, item), "{item}");
        }
    }

    // XML allows each attribute once per tag, and `xmlns` is one: strict parsers refuse
    // the whole file. roxmltree does since 0.21.3; before that Conformica read it.
    #[test]
    fn a_default_namespace_declared_twice_is_malformed() {
        let ns = r#"xmlns="http://www.imsproject.org/xsd/imscp_rootv1p1p2""#;
        let manifest = |attrs: &str| {
            format!(r#"<manifest identifier="m" {attrs}><organizations/><resources/></manifest>"#)
        };
        assert!(parse(&manifest(ns)).0.is_some());
        let (parsed, findings) = parse(&manifest(&format!("{ns} {ns}")));
        assert!(parsed.is_none());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_MALFORMED_XML);
        assert_eq!(findings[0].severity, Severity::Error);
    }

    // APP-04: a manifest packed with more elements than MAX_XML_NODES must be
    // rejected, never grow roxmltree's arena without bound (Prime Directive 2).
    #[test]
    fn node_bomb_is_capped_not_oom() {
        let mut xml = String::from("<manifest><organizations/><resources>");
        xml.push_str(&"<x/>".repeat(MAX_XML_NODES as usize + 50_000));
        xml.push_str("</resources></manifest>");
        let (manifest, findings) = parse(&xml); // returns rather than aborting
        assert!(manifest.is_none());
        assert!(findings.iter().any(|f| f.rule_id == RULE_MALFORMED_XML));
    }

    // APP-04: DTD-based entity bombs and external-entity XXE are rejected up front
    // (allow_dtd stays false), so they can't expand or read the filesystem.
    #[test]
    fn entity_bombs_and_xxe_are_rejected() {
        let laughs = "<?xml version=\"1.0\"?><!DOCTYPE m [<!ENTITY a \"AAAAAAAA\">\
            <!ENTITY b \"&a;&a;&a;&a;\"><!ENTITY c \"&b;&b;&b;&b;\">]><manifest>&c;</manifest>";
        let (m, f) = parse(laughs);
        assert!(m.is_none() && !f.is_empty());
        let xxe = "<?xml version=\"1.0\"?><!DOCTYPE m [<!ENTITY x SYSTEM \"file:///etc/passwd\">]>\
            <manifest>&x;</manifest>";
        let (m2, f2) = parse(xxe);
        assert!(m2.is_none() && !f2.is_empty());
    }

    // APP-04: an over-gate manifest with an undeclared prefix SKIPS the namespace
    // recovery loop (its 32x reparse/recopy storm) — proven by the malformed-XML
    // finding rather than the "recovered & flagged" (VAL-UNDECLARED-NS) path.
    #[test]
    fn large_undeclared_namespace_manifest_skips_recovery() {
        let mut xml = String::from("<manifest>");
        xml.push_str(&"<x/>".repeat(150_000)); // ~600 KiB, over MAX_NAMESPACE_RECOVERY_BYTES
        xml.push_str("<imsss:item/></manifest>"); // imsss: is undeclared
        let (manifest, findings) = parse(&xml);
        assert!(manifest.is_none());
        assert!(findings.iter().any(|f| f.rule_id == RULE_MALFORMED_XML));
        assert!(!findings.iter().any(|f| f.rule_id == RULE_UNDECLARED_NS));
    }

    #[test]
    fn recovers_from_undeclared_namespace_prefixes_and_flags_them() {
        // The real-world authoring-tool defect: namespace declarations mangled to
        // `_xmlns:` attributes, so imsss/adlcp prefixes are used but never declared.
        let xml = r#"<manifest identifier="m" version="1.0"
              xmlns="http://www.adlnet.org/xsd/adlcp_v1p3"
              xmlns:_xmlns="xmlns" _xmlns:imsss="http://www.imsglobal.org/xsd/imsss">
          <metadata><schema>ADL SCORM</schema><schemaversion>2004 3rd Edition</schemaversion></metadata>
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r"><title>T</title>
              <imsss:sequencing><imsss:deliveryControls completionSetByContent="true"/></imsss:sequencing>
            </item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormType="sco" href="index.html"/></resources>
        </manifest>"#;
        let (manifest, findings) = parse(xml);
        // Recovered: the tree parses despite the undeclared prefixes...
        let manifest = manifest.expect("manifest recovered from undeclared namespaces");
        assert_eq!(manifest.organizations[0].items[0].identifier, "i");
        assert_eq!(
            manifest.version,
            ScormVersion::V2004 {
                edition: Some("3rd Edition".into())
            }
        );
        // ...and the malformation is flagged. imsss/adlcp are KNOWN SCORM prefixes, so
        // recovery-by-local-name is faithful: this is a Warning (Conformant-with-warnings),
        // not the Non-conformant a strict-letter Error would assert — lenient LMSs run it.
        let ns = findings
            .iter()
            .find(|f| f.rule_id == RULE_UNDECLARED_NS)
            .expect("undeclared-namespace finding");
        assert_eq!(ns.severity, Severity::Warning);
        assert!(ns.message.contains("imsss") && ns.message.contains("adlcp"));
        // It is the known-prefix rule, NOT the foreign one.
        assert!(!findings
            .iter()
            .any(|f| f.rule_id == RULE_UNDECLARED_NS_FOREIGN));
    }

    #[test]
    fn an_undeclared_foreign_prefix_is_indeterminate_not_a_clean_warning() {
        // An undeclared prefix that is NOT a known SCORM/CP prefix: recovery matched by
        // local name and discarded the URI, so Conformica can't vouch the recovered
        // elements are SCORM rather than foreign content — the foreign rule fires (→
        // Indeterminate via verdict_tier), not the plain known-prefix Warning.
        let xml = r#"<manifest identifier="m" version="1.0"
              xmlns="http://www.imsglobal.org/xsd/imscp_v1p1"
              xmlns:_xmlns="xmlns" _xmlns:vendor="urn:acme">
          <metadata><schema>ADL SCORM</schema><schemaversion>1.2</schemaversion></metadata>
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r"><title>T</title>
              <vendor:objective vendor:objectiveID="x"/>
            </item>
          </organization></organizations>
          <resources><resource identifier="r" href="index.html"/></resources>
        </manifest>"#;
        let (manifest, findings) = parse(xml);
        assert!(
            manifest.is_some(),
            "recovered so the tree can still be built"
        );
        let ns = findings
            .iter()
            .find(|f| f.rule_id == RULE_UNDECLARED_NS_FOREIGN)
            .expect("foreign-namespace finding");
        assert_eq!(ns.severity, Severity::Warning); // severity is Warning; the rule_id drives Indeterminate
        assert!(ns.message.contains("vendor"));
        // NOT the known-prefix rule.
        assert!(!findings.iter().any(|f| f.rule_id == RULE_UNDECLARED_NS));
    }

    #[test]
    fn bare_xmlns_mangling_of_known_prefixes_is_a_warning_not_foreign() {
        // The REAL authoring-tool defect (adversarial-review regression): `xmlns:adlcp=…`
        // corrupted to the attribute `_xmlns:adlcp=…` with NO companion `xmlns:_xmlns`
        // declaration. roxmltree then reports `_xmlns` ITSELF as undeclared — but it is
        // the mangling's own marker, not foreign content. The finding must stay the
        // known-prefix Warning (the exact case the rule targets), NOT route to
        // Indeterminate via the foreign rule.
        let xml = r#"<manifest identifier="m" version="1.0"
              xmlns="http://www.imsglobal.org/xsd/imscp_v1p1"
              _xmlns:adlcp="http://www.adlnet.org/xsd/adlcp_v1p3"
              _xmlns:imsss="http://www.imsglobal.org/xsd/imsss">
          <metadata><schema>ADL SCORM</schema><schemaversion>2004 3rd Edition</schemaversion></metadata>
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r"><title>T</title><imsss:sequencing/></item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormType="sco" href="index.html"/></resources>
        </manifest>"#;
        let (manifest, findings) = parse(xml);
        assert!(manifest.is_some(), "recovered");
        let ns = findings
            .iter()
            .find(|f| f.rule_id == RULE_UNDECLARED_NS)
            .expect("known-prefix warning, not foreign");
        assert_eq!(ns.severity, Severity::Warning);
        // `_xmlns` is recovery noise — it must NOT be listed as an undeclared prefix...
        assert!(!ns.message.contains("'_xmlns'"));
        // ...and the genuine prefixes are named.
        assert!(ns.message.contains("imsss") && ns.message.contains("adlcp"));
        assert!(!findings
            .iter()
            .any(|f| f.rule_id == RULE_UNDECLARED_NS_FOREIGN));
    }

    #[test]
    fn an_undeclared_standard_schema_prefix_is_a_warning_not_foreign() {
        // xsi:schemaLocation is on nearly every real 2004 manifest; an undeclared `xsi`
        // (or dc/dcterms) carries only schema hints / metadata, never SCORM structure, so
        // recovery is faithful — a Warning, not Indeterminate (adversarial-review regression).
        let xml = r#"<manifest identifier="m" version="1.0"
              xmlns="http://www.imsglobal.org/xsd/imscp_v1p1"
              xsi:schemaLocation="http://www.imsglobal.org/xsd/imscp_v1p1 imscp.xsd">
          <metadata><schema>ADL SCORM</schema><schemaversion>2004 3rd Edition</schemaversion></metadata>
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r"><title>T</title></item>
          </organization></organizations>
          <resources><resource identifier="r" href="index.html"/></resources>
        </manifest>"#;
        let (manifest, findings) = parse(xml);
        assert!(manifest.is_some(), "recovered");
        let ns = findings
            .iter()
            .find(|f| f.rule_id == RULE_UNDECLARED_NS)
            .expect("known/faithful warning, not foreign");
        assert_eq!(ns.severity, Severity::Warning);
        assert!(!findings
            .iter()
            .any(|f| f.rule_id == RULE_UNDECLARED_NS_FOREIGN));
    }

    #[test]
    fn namespace_recovery_ignores_a_manifest_literal_inside_a_comment() {
        // A pre-root comment containing "<manifest" must not be the injection
        // target — recovery has to declare the prefix on the real root element.
        let xml = r#"<?xml version="1.0"?>
            <!-- sample: <manifest> goes here -->
            <manifest identifier="m" xmlns="x" xmlns:_xmlns="xmlns" _xmlns:imsss="y">
              <organizations default="o"><organization identifier="o">
                <item identifier="i" identifierref="r"><title>T</title>
                  <imsss:sequencing/>
                </item>
              </organization></organizations>
              <resources><resource identifier="r" href="index.html"/></resources>
            </manifest>"#;
        let (manifest, findings) = parse(xml);
        let manifest = manifest.expect("recovered despite the comment containing <manifest");
        assert_eq!(manifest.organizations[0].items[0].identifier, "i");
        assert!(findings.iter().any(|f| f.rule_id == RULE_UNDECLARED_NS));
    }

    #[test]
    fn a_well_formed_manifest_gets_no_undeclared_namespace_finding() {
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r"><title>T</title></item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormtype="sco" href="index.html"/></resources>
        </manifest>"#;
        let (manifest, findings) = parse(xml);
        assert!(manifest.is_some());
        assert!(!findings.iter().any(|f| f.rule_id == RULE_UNDECLARED_NS));
    }

    #[test]
    fn non_manifest_root_is_a_finding() {
        let (manifest, findings) = parse("<other/>");
        assert!(manifest.is_none());
        assert_eq!(findings[0].rule_id, RULE_NO_MANIFEST);
    }

    #[test]
    fn detects_scorm_2004_edition() {
        let xml = r#"<manifest xmlns:adlcp="x">
          <metadata><schemaversion>2004 4th Edition</schemaversion></metadata>
          <organizations/><resources/>
        </manifest>"#;
        let (manifest, _) = parse(xml);
        assert_eq!(
            manifest.unwrap().version,
            ScormVersion::V2004 {
                edition: Some("4th Edition".into())
            }
        );
    }

    #[test]
    fn asset_typing_and_container_item_has_no_launch_url() {
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations><organization identifier="o">
            <item identifier="container"><title>Container</title></item>
          </organization></organizations>
          <resources>
            <resource identifier="a" adlcp:scormtype="asset" href="img.png"/>
          </resources>
        </manifest>"#;
        let (manifest, _) = parse(xml);
        let manifest = manifest.unwrap();
        assert_eq!(manifest.resources[0].scorm_type, Some(ScormType::Asset));
        assert!(manifest.organizations[0].items[0].launch_url.is_none());
    }

    #[test]
    fn findings_are_byte_reproducible() {
        // FR-VAL-07: the same package, parsed and inventoried twice, must yield
        // byte-identical findings.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "x").unwrap();
        std::fs::write(dir.path().join("extra.css"), "x").unwrap();
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations default="o"><organization identifier="o"><title>T</title>
            <item identifier="i" identifierref="r"><title>I</title></item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormtype="sco" href="index.html">
            <file href="index.html"/><file href="missing.js"/>
          </resource></resources>
        </manifest>"#;
        let run = || {
            let (m, mut f) = parse(xml);
            f.extend(check_file_inventory(&m.unwrap(), dir.path()));
            f
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn references_outside_the_package_are_reported_missing_not_probed() {
        let dir = tempfile::tempdir().unwrap();
        let xml = r#"<manifest><organizations/><resources>
          <resource identifier="abs" href="/etc/passwd"/>
          <resource identifier="up" href="../../../etc/hosts"/>
          <resource identifier="win" href="C:\Windows\win.ini"/>
          <resource identifier="cdn" href="https://cdn.example/app.js"/>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());
        for needle in ["/etc/passwd", "etc/hosts", "win.ini"] {
            assert!(
                findings
                    .iter()
                    .any(|f| f.rule_id == RULE_MISSING_FILE && f.message.contains(needle)),
                "expected a missing-file finding for {needle}"
            );
        }
        // Remote content is legal and isn't a package file.
        assert!(!findings
            .iter()
            .any(|f| f.rule_id == RULE_MISSING_FILE && f.message.contains("cdn.example")));
    }

    #[test]
    fn missing_required_identifier_is_an_error() {
        let xml = r#"<manifest><organizations><organization>
          <item identifierref="r"><title>I</title></item>
        </organization></organizations>
        <resources><resource href="a.html"/></resources></manifest>"#;
        let (_, findings) = parse(xml);
        let count = findings
            .iter()
            .filter(|f| f.rule_id == RULE_MISSING_IDENTIFIER)
            .count();
        assert_eq!(
            count, 3,
            "organization, item, and resource each missing identifier"
        );
    }

    #[test]
    fn deeply_nested_items_are_flagged_not_fatal() {
        let depth = 5000;
        let mut xml = String::from(r#"<manifest><organizations><organization identifier="o">"#);
        for n in 0..depth {
            xml.push_str(&format!("<item identifier=\"i{n}\">"));
        }
        for _ in 0..depth {
            xml.push_str("</item>");
        }
        xml.push_str("</organization></organizations><resources/></manifest>");
        let (manifest, findings) = parse(&xml);
        // Rejected before any tree is built — a finding, never a stack overflow.
        assert!(
            manifest.is_none(),
            "pathological depth is rejected, not fatal"
        );
        assert!(findings.iter().any(|f| f.rule_id == RULE_MANIFEST_TOO_DEEP));
    }

    #[test]
    fn file_presence_is_case_sensitive_and_os_independent() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "x").unwrap();
        let xml = r#"<manifest><organizations/><resources>
          <resource identifier="r" href="Index.html"><file href="Index.html"/></resource>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_MISSING_FILE && f.message.contains("Index.html")));
    }

    #[test]
    fn dangling_default_organization_is_a_finding() {
        let xml = r#"<manifest><organizations default="ghost">
          <organization identifier="real"><title>T</title></organization>
        </organizations><resources/></manifest>"#;
        let (_, findings) = parse(xml);
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_DANGLING_DEFAULT_ORG));
    }

    #[test]
    fn prefixed_homonym_does_not_shadow_cp_identifier() {
        let xml = r#"<manifest xmlns:foo="urn:x"><organizations/><resources>
          <resource foo:identifier="bad" identifier="good" href="a.html"/>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        assert_eq!(manifest.unwrap().resources[0].identifier, "good");
    }

    #[test]
    fn dot_and_double_slash_segments_resolve_to_the_real_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("index.html"), "x").unwrap();
        std::fs::write(dir.path().join("sub/page.html"), "x").unwrap();
        let xml = r#"<manifest><organizations/><resources>
          <resource identifier="r" href="./index.html">
            <file href="./index.html"/><file href="sub/./page.html"/><file href="sub//page.html"/>
          </resource></resources></manifest>"#;
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());
        // `./`, `//`, and `sub/./` all canonicalize to the present file — so no
        // false missing-file and no false unreferenced-file (the regression).
        assert!(
            !findings.iter().any(|f| f.rule_id == RULE_MISSING_FILE),
            "no false missing: {findings:?}"
        );
        assert!(
            !findings.iter().any(|f| f.rule_id == RULE_UNREFERENCED_FILE),
            "no false unreferenced: {findings:?}"
        );
    }

    #[test]
    fn in_bounds_parent_segments_resolve_inside_the_package() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "x").unwrap();
        let xml = r#"<manifest><organizations/><resources>
          <resource identifier="r" href="sub/../index.html"><file href="sub/../index.html"/></resource>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());
        assert!(
            !findings.iter().any(|f| f.rule_id == RULE_MISSING_FILE),
            "{findings:?}"
        );
    }

    #[test]
    fn file_scheme_and_unc_references_are_reported_missing() {
        let dir = tempfile::tempdir().unwrap();
        let xml = r#"<manifest><organizations/><resources>
          <resource identifier="f" href="file:///etc/passwd"/>
          <resource identifier="u" href="\\host\share\secret"/>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        let findings = check_file_inventory(&manifest.unwrap(), dir.path());
        // Neither is legitimate external web content; both are surfaced, unstatted.
        assert_eq!(
            findings
                .iter()
                .filter(|f| f.rule_id == RULE_MISSING_FILE)
                .count(),
            2,
            "{findings:?}"
        );
    }

    #[test]
    fn whitespace_padded_ids_are_normalized() {
        // default=" o " resolves to organization "o" and identifierref=" r " to
        // resource "r" — no false dangling on a conformant manifest.
        let xml = r#"<manifest><organizations default=" o ">
          <organization identifier="o"><title>T</title>
            <item identifier="i" identifierref=" r "><title>I</title></item>
          </organization></organizations>
          <resources><resource identifier="r" href="a.html"/></resources></manifest>"#;
        let (_, findings) = parse(xml);
        assert!(
            !findings
                .iter()
                .any(|f| f.rule_id == RULE_DANGLING_DEFAULT_ORG),
            "{findings:?}"
        );
        assert!(
            !findings
                .iter()
                .any(|f| f.rule_id == RULE_DANGLING_IDENTIFIERREF),
            "{findings:?}"
        );
    }

    #[test]
    fn whitespace_only_difference_is_a_duplicate_identifier() {
        let xml = r#"<manifest><organizations><organization identifier="o">
          <item identifier="o "><title>I</title></item>
        </organization></organizations><resources/></manifest>"#;
        let (_, findings) = parse(xml);
        assert!(findings
            .iter()
            .any(|f| f.rule_id == RULE_DUPLICATE_IDENTIFIER));
    }

    #[test]
    fn launch_url_keeps_base_when_query_contains_a_url() {
        let xml = r#"<manifest xmlns:adlcp="x"><organizations><organization identifier="o">
          <item identifier="i" identifierref="r"><title>I</title></item>
        </organization></organizations>
        <resources xml:base="content/">
          <resource identifier="r" adlcp:scormtype="sco" href="player.html?src=http://cdn/x.mp4"/>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        let item = &manifest.unwrap().organizations[0].items[0];
        assert_eq!(
            item.launch_url.as_deref(),
            Some("content/player.html?src=http://cdn/x.mp4")
        );
    }

    #[test]
    fn structural_findings_are_anchored_to_their_node() {
        let dir = tempfile::tempdir().unwrap();
        let xml = r#"<manifest>
          <organizations><organization identifier="o">
            <item identifier="dup" identifierref="ghost"><title>I</title></item>
          </organization></organizations>
          <resources><resource identifier="dup" href="missing.html"/></resources>
        </manifest>"#;
        let (manifest, mut findings) = parse(xml);
        findings.extend(check_file_inventory(&manifest.unwrap(), dir.path()));
        let node_of = |rule: &str| {
            findings
                .iter()
                .find(|f| f.rule_id == rule)
                .and_then(|f| f.node.clone())
        };
        assert_eq!(node_of(RULE_DANGLING_IDENTIFIERREF).as_deref(), Some("dup"));
        assert_eq!(node_of(RULE_DUPLICATE_IDENTIFIER).as_deref(), Some("dup"));
        assert_eq!(node_of(RULE_MISSING_FILE).as_deref(), Some("dup"));
    }

    #[test]
    fn default_launch_is_first_launchable_of_default_org() {
        let (manifest, _) = parse(&minimal_12());
        assert_eq!(
            default_launch(&manifest.unwrap()).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn id_less_node_findings_are_not_cross_anchored() {
        // Two items both missing their identifier must not both anchor to "" —
        // that would light every id-less node's status in the tree (FR-UI-01).
        let xml = r#"<manifest><organizations><organization identifier="o">
          <item identifierref="ghostA"><title>A</title></item>
          <item identifierref="ghostB"><title>B</title></item>
        </organization></organizations><resources/></manifest>"#;
        let (_, findings) = parse(xml);
        assert!(findings
            .iter()
            .filter(|f| f.rule_id == RULE_DANGLING_IDENTIFIERREF)
            .all(|f| f.node.is_none()));
    }

    #[test]
    fn selftest_12_fixture_is_clean_and_launchable() {
        let root = crate::testsupport::fixtures_root().join("selftest/scorm12");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        assert_eq!(
            default_launch(&manifest).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn selftest_2004_fixture_is_clean_launchable_and_detected_as_2004() {
        let root = crate::testsupport::fixtures_root().join("selftest/scorm2004");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        // Must be detected as 2004 so the host loads the API_1484_11 runtime.
        assert_eq!(
            manifest.version,
            ScormVersion::V2004 {
                edition: Some("4th Edition".into())
            }
        );
        assert_eq!(
            default_launch(&manifest).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn selftest_invalid_state_fixture_is_clean_and_launchable() {
        // The manifest itself is valid; the fixture is "invalid-state" only at
        // runtime (the SCO calls before Initialize), which runtime.rs flags.
        let root = crate::testsupport::fixtures_root().join("selftest/invalid-state");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        assert_eq!(
            default_launch(&manifest).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn selftest_init_reader_fixture_seeds_launch_context() {
        let root = crate::testsupport::fixtures_root().join("selftest/init-reader");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        // The SCO asserts these exact seeded values; the launch target must carry
        // them from the manifest or the on-device self-test would read defaults.
        let target = default_launch(&manifest).unwrap();
        assert_eq!(target.url, "index.html");
        assert_eq!(
            target.data_from_lms.as_deref(),
            Some("conformica-launch-data")
        );
        assert_eq!(target.mastery_score.as_deref(), Some("80"));
    }

    #[test]
    fn selftest_init_reader_2004_fixture_seeds_measure_init() {
        let root = crate::testsupport::fixtures_root().join("selftest/init-reader-2004");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        // The SCO asserts these exact seeded values; the launch target must carry the
        // 2004 measure-init from the manifest (FR-S20-05) — completionThreshold's
        // minProgressMeasure and the primary objective's minNormalizedMeasure — or the
        // on-device self-test would read empty defaults.
        let target = default_launch(&manifest).unwrap();
        assert_eq!(target.url, "index.html");
        assert_eq!(
            target.data_from_lms.as_deref(),
            Some("conformica-launch-data")
        );
        assert_eq!(target.completion_threshold.as_deref(), Some("0.8"));
        assert_eq!(target.scaled_passing_score.as_deref(), Some("0.6"));
    }

    #[test]
    fn selftest_suspend_resume_fixture_is_clean_and_launchable() {
        let root = crate::testsupport::fixtures_root().join("selftest/suspend-resume");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        assert_eq!(
            default_launch(&manifest).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn selftest_no_terminate_fixture_is_clean_and_launchable() {
        let root = crate::testsupport::fixtures_root().join("selftest/no-terminate");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "{findings:?}"
        );
        assert_eq!(
            default_launch(&manifest).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn relative_assets_fixture_is_clean_and_launchable() {
        let root = crate::testsupport::fixtures_root().join("scorm12/relative-assets");
        let xml = std::fs::read_to_string(root.join("imsmanifest.xml")).unwrap();
        let (manifest, mut findings) = parse(&xml);
        let manifest = manifest.unwrap();
        findings.extend(check_file_inventory(&manifest, &root));
        assert!(
            !findings.iter().any(|f| f.severity == Severity::Error),
            "clean SCO with relative assets: {findings:?}"
        );
        assert_eq!(
            default_launch(&manifest).map(|t| t.url).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn parses_item_init_values_and_default_launch_carries_them() {
        let xml = r#"<manifest xmlns:adlcp="x">
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r">
              <title>Lesson</title>
              <adlcp:masteryscore>0.8</adlcp:masteryscore>
              <adlcp:datafromlms>hello-sco</adlcp:datafromlms>
            </item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormtype="sco" href="index.html"/></resources>
        </manifest>"#;
        let (manifest, _) = parse(xml);
        let manifest = manifest.unwrap();
        let item = &manifest.organizations[0].items[0];
        assert_eq!(item.mastery_score.as_deref(), Some("0.8"));
        assert_eq!(item.data_from_lms.as_deref(), Some("hello-sco"));
        let target = default_launch(&manifest).unwrap();
        assert_eq!(target.url, "index.html");
        assert_eq!(target.mastery_score.as_deref(), Some("0.8"));
        assert_eq!(target.data_from_lms.as_deref(), Some("hello-sco"));
    }

    /// Parse a single launchable item carrying `inner` XML and return it. The adlcp/
    /// imsss namespaces are declared so the FR-S20-05 measure elements resolve.
    fn item_with(inner: &str) -> Item {
        let xml = format!(
            r#"<manifest xmlns:adlcp="x" xmlns:imsss="y">
              <organizations default="o"><organization identifier="o">
                <item identifier="i" identifierref="r"><title>L</title>{inner}</item>
              </organization></organizations>
              <resources><resource identifier="r" adlcp:scormtype="sco" href="index.html"/></resources>
            </manifest>"#
        );
        parse(&xml).0.unwrap().organizations[0].items[0].clone()
    }

    #[test]
    fn completion_threshold_prefers_min_progress_measure_independent_of_completed_by_measure() {
        // 4th-Ed attribute form: minProgressMeasure IS the value, even when
        // completedByMeasure="false" (the reconciled spec rule — completedByMeasure
        // only supplies the default, it does not gate exposure). progressWeight is
        // rollup-only and must not leak.
        let item = item_with(
            r#"<adlcp:completionThreshold completedByMeasure="false" minProgressMeasure="0.8" progressWeight="1.0"/>"#,
        );
        assert_eq!(item.completion_threshold.as_deref(), Some("0.8"));
    }

    #[test]
    fn completion_threshold_reads_the_legacy_text_form() {
        // 2nd/3rd-Ed legacy form: the element's own text is the value.
        let item = item_with(r#"<adlcp:completionThreshold>0.7</adlcp:completionThreshold>"#);
        assert_eq!(item.completion_threshold.as_deref(), Some("0.7"));
    }

    #[test]
    fn completion_threshold_defaults_to_one_only_for_completed_by_measure() {
        // completedByMeasure="true" with no minProgressMeasure → the 1.0 default.
        let yes = item_with(r#"<adlcp:completionThreshold completedByMeasure="true"/>"#);
        assert_eq!(yes.completion_threshold.as_deref(), Some("1.0"));
        // completedByMeasure="false" with no value → uninitialized, NOT a false 1.0
        // (the easiest place to seed a false completion verdict; Prime Directive 1).
        let no = item_with(r#"<adlcp:completionThreshold completedByMeasure="false"/>"#);
        assert_eq!(no.completion_threshold, None);
        // No element at all → uninitialized.
        assert_eq!(item_with("").completion_threshold, None);
    }

    #[test]
    fn completion_threshold_out_of_range_is_dropped_not_clamped() {
        // A value the runtime would reject — and could turn into a false completion —
        // is never seeded; empty is the lie-proof default.
        assert_eq!(
            item_with(r#"<adlcp:completionThreshold minProgressMeasure="1.5"/>"#)
                .completion_threshold,
            None
        );
        assert_eq!(
            item_with(r#"<adlcp:completionThreshold minProgressMeasure="-0.1"/>"#)
                .completion_threshold,
            None
        );
        assert_eq!(
            item_with(r#"<adlcp:completionThreshold minProgressMeasure="lots"/>"#)
                .completion_threshold,
            None
        );
    }

    #[test]
    fn scaled_passing_score_only_when_primary_objective_satisfied_by_measure() {
        let seq = |attrs: &str, measure: &str| {
            format!(
                r#"<imsss:sequencing><imsss:objectives><imsss:primaryObjective {attrs} objectiveID="p">{measure}</imsss:primaryObjective></imsss:objectives></imsss:sequencing>"#
            )
        };
        let measure = "<imsss:minNormalizedMeasure>0.6</imsss:minNormalizedMeasure>";
        // satisfiedByMeasure="true" + measure → seeded.
        assert_eq!(
            item_with(&seq(r#"satisfiedByMeasure="true""#, measure))
                .scaled_passing_score
                .as_deref(),
            Some("0.6")
        );
        // satisfiedByMeasure="true" + no measure → the 1.0 default (§4.2.22.1).
        assert_eq!(
            item_with(&seq(r#"satisfiedByMeasure="true""#, ""))
                .scaled_passing_score
                .as_deref(),
            Some("1.0")
        );
        // satisfiedByMeasure="false" → not seeded, even with a measure present.
        assert_eq!(
            item_with(&seq(r#"satisfiedByMeasure="false""#, measure)).scaled_passing_score,
            None
        );
        // attribute absent (defaults false) → not seeded.
        assert_eq!(item_with(&seq("", measure)).scaled_passing_score, None);
    }

    #[test]
    fn scaled_passing_score_ignores_non_primary_objectives_and_out_of_range() {
        // A non-primary <objective> never feeds scaled_passing_score, even with
        // satisfiedByMeasure="true" on it — only the primary objective is consulted.
        let only_secondary = item_with(
            r#"<imsss:sequencing><imsss:objectives>
                 <imsss:objective satisfiedByMeasure="true" objectiveID="s"><imsss:minNormalizedMeasure>0.6</imsss:minNormalizedMeasure></imsss:objective>
               </imsss:objectives></imsss:sequencing>"#,
        );
        assert_eq!(only_secondary.scaled_passing_score, None);
        // measureType is -1..1; an out-of-range measure is dropped, never clamped.
        let oor = item_with(
            r#"<imsss:sequencing><imsss:objectives>
                 <imsss:primaryObjective satisfiedByMeasure="true" objectiveID="p"><imsss:minNormalizedMeasure>1.5</imsss:minNormalizedMeasure></imsss:primaryObjective>
               </imsss:objectives></imsss:sequencing>"#,
        );
        assert_eq!(oor.scaled_passing_score, None);
    }

    #[test]
    fn measure_init_values_ride_the_default_launch_target() {
        // End-to-end: both seeds flow Item → LaunchTarget exactly like
        // masteryscore/datafromlms, so the launch carries them to host.html.
        let xml = r#"<manifest xmlns:adlcp="x" xmlns:imsss="y">
          <organizations default="o"><organization identifier="o">
            <item identifier="i" identifierref="r"><title>L</title>
              <adlcp:completionThreshold minProgressMeasure="0.8"/>
              <imsss:sequencing><imsss:objectives>
                <imsss:primaryObjective satisfiedByMeasure="true" objectiveID="p"><imsss:minNormalizedMeasure>0.6</imsss:minNormalizedMeasure></imsss:primaryObjective>
              </imsss:objectives></imsss:sequencing>
            </item>
          </organization></organizations>
          <resources><resource identifier="r" adlcp:scormtype="sco" href="index.html"/></resources>
        </manifest>"#;
        let target = default_launch(&parse(xml).0.unwrap()).unwrap();
        assert_eq!(target.completion_threshold.as_deref(), Some("0.8"));
        assert_eq!(target.scaled_passing_score.as_deref(), Some("0.6"));
    }

    #[test]
    fn measure_seeds_are_canonicalized_to_a_host_acceptable_decimal() {
        // Spec-valid xs:decimal lexical forms that scorm-again's setter regex rejects
        // (leading dot, leading +, bare trailing dot, over-precision/zero-padding) must
        // still be SEEDED — canonicalized — not advertised then silently dropped at the
        // host (FR-S20-05). The adversarial review caught Rust forwarding the verbatim
        // ".5"/"+0.6"/"1." which the host's 406-throwing setter threw away.
        let ct = |v: &str| {
            item_with(&format!(
                r#"<adlcp:completionThreshold minProgressMeasure="{v}"/>"#
            ))
            .completion_threshold
        };
        assert_eq!(ct(".5").as_deref(), Some("0.5"));
        assert_eq!(ct("+0.5").as_deref(), Some("0.5"));
        assert_eq!(ct("1.").as_deref(), Some("1"));
        assert_eq!(ct("0.5000000000000000000").as_deref(), Some("0.5")); // 19 frac digits
        assert_eq!(ct("00000000000.5").as_deref(), Some("0.5")); // 11 int digits
                                                                 // A form the host already accepts is preserved verbatim (no gratuitous rewrite).
        assert_eq!(ct("0.8").as_deref(), Some("0.8"));
        assert_eq!(ct("0.50").as_deref(), Some("0.50"));
        assert_eq!(ct("1").as_deref(), Some("1"));
        assert_eq!(ct("0").as_deref(), Some("0"));
        // scaled_passing_score canonicalizes its own forms, including a valid negative.
        let sps = |v: &str| {
            item_with(&format!(
                r#"<imsss:sequencing><imsss:objectives><imsss:primaryObjective satisfiedByMeasure="true" objectiveID="p"><imsss:minNormalizedMeasure>{v}</imsss:minNormalizedMeasure></imsss:primaryObjective></imsss:objectives></imsss:sequencing>"#
            ))
            .scaled_passing_score
        };
        assert_eq!(sps("+0.6").as_deref(), Some("0.6"));
        assert_eq!(sps("-.5").as_deref(), Some("-0.5"));
        assert_eq!(sps("-0.5").as_deref(), Some("-0.5")); // already canonical → preserved
    }

    #[test]
    fn xs_boolean_numeric_literals_gate_the_measure_seeds() {
        // completedByMeasure / satisfiedByMeasure are xs:boolean: "1"/"0" are valid
        // lexical forms and must be honored, not dropped (FR-S20-05).
        // completedByMeasure="1" with no measure → the 1.0 default.
        assert_eq!(
            item_with(r#"<adlcp:completionThreshold completedByMeasure="1"/>"#)
                .completion_threshold
                .as_deref(),
            Some("1.0")
        );
        // completedByMeasure="0" with no measure → unset (same as "false").
        assert_eq!(
            item_with(r#"<adlcp:completionThreshold completedByMeasure="0"/>"#)
                .completion_threshold,
            None
        );
        // satisfiedByMeasure="1" gates scaled_passing_score on.
        assert_eq!(
            item_with(
                r#"<imsss:sequencing><imsss:objectives><imsss:primaryObjective satisfiedByMeasure="1" objectiveID="p"><imsss:minNormalizedMeasure>0.6</imsss:minNormalizedMeasure></imsss:primaryObjective></imsss:objectives></imsss:sequencing>"#
            )
            .scaled_passing_score
            .as_deref(),
            Some("0.6")
        );
        // satisfiedByMeasure="0" → not seeded.
        assert_eq!(
            item_with(
                r#"<imsss:sequencing><imsss:objectives><imsss:primaryObjective satisfiedByMeasure="0" objectiveID="p"><imsss:minNormalizedMeasure>0.6</imsss:minNormalizedMeasure></imsss:primaryObjective></imsss:objectives></imsss:sequencing>"#
            )
            .scaled_passing_score,
            None
        );
    }

    #[test]
    fn default_launch_is_none_when_nothing_is_launchable() {
        let xml = r#"<manifest><organizations><organization identifier="o">
          <item identifier="i"><title>Container only</title></item>
        </organization></organizations><resources/></manifest>"#;
        let (manifest, _) = parse(xml);
        assert!(default_launch(&manifest.unwrap()).is_none());
    }

    #[test]
    fn bare_base_attribute_does_not_shadow_xml_base() {
        let xml = r#"<manifest xmlns:adlcp="x"><organizations/><resources>
          <resource identifier="r" base="../../etc/" xml:base="content/" adlcp:scormtype="sco" href="a.html"/>
        </resources></manifest>"#;
        let (manifest, _) = parse(xml);
        assert_eq!(
            manifest.unwrap().resources[0].xml_base.as_deref(),
            Some("content/")
        );
    }

    // ---- Line numbers on manifest findings -------------------------------------
    // Each sample has defects on known lines, written with the line in a comment
    // at the end of the line so a reader can check the expectation at a glance.

    /// SCORM 1.2 manifest with a defect on known lines.
    const LINES_12: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest identifier="m" version="1.2" xmlns="http://www.imsproject.org/xsd/imscp_rootv1p1p2" xmlns:adlcp="http://www.adlnet.org/xsd/adlcp_rootv1p2">
  <organizations default="no-such-org"><!-- 3: dangling default -->
    <organization identifier="org">
      <title>Course</title>
      <item identifier="one" identifierref="nowhere"><!-- 6: dangling identifierref -->
        <title>One</title>
      </item>
      <item identifier="two" identifierref="nohref">
        <title>Two</title>
      </item>
      <item identifier="one" identifierref="res"><!-- 12: duplicate of line 6 -->
        <title>Three</title>
      </item>
      <item identifierref="res"><title>No id</title></item><!-- 15: missing identifier -->
    </organization>
  </organizations>
  <resources>
    <resource identifier="res" type="webcontent" adlcp:scormtype="sco" href="index.html">
      <file href="index.html"/>
      <file href="lesson.js"/><!-- 21: missing file -->
    </resource>
    <resource identifier="nohref" type="webcontent" adlcp:scormtype="sco"><!-- 23: no href -->
    </resource>
  </resources>
</manifest>
"#;

    /// SCORM 2004 manifest with defects on known lines (other lines than 1.2's).
    const LINES_2004: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest identifier="m" version="1.0"
          xmlns="http://www.imsglobal.org/xsd/imscp_v1p1"
          xmlns:adlcp="http://www.adlnet.org/xsd/adlcp_v1p3">
  <metadata>
    <schema>ADL SCORM</schema>
    <schemaversion>2004 4th Edition</schemaversion>
  </metadata>
  <organizations default="org">
    <organization identifier="org">
      <title>Course</title>
      <item identifier="lesson" identifierref="gone"><!-- 12: dangling identifierref -->
        <title>Lesson</title>
      </item>
      <item identifier="quiz" identifierref="nohref">
        <title>Quiz</title>
      </item>
    </organization>
  </organizations>
  <resources>
    <resource identifier="res" type="webcontent" adlcp:scormType="sco" href="missing.html"><!-- 21: missing href file -->
      <file href="index.html"/>
    </resource>
    <resource identifier="nohref" type="webcontent" adlcp:scormType="sco"><!-- 24: no href -->
    </resource>
    <resource type="webcontent" adlcp:scormType="asset" href="index.html"/><!-- 26: missing identifier -->
    <resource identifier="res" type="webcontent" adlcp:scormType="asset" href="index.html"/><!-- 27: duplicate of line 21 -->
  </resources>
</manifest>
"#;

    /// `(rule, line)` of every finding, in emission order.
    fn rule_lines(findings: &[Finding]) -> Vec<(String, Option<u32>)> {
        findings
            .iter()
            .map(|f| {
                let loc = f
                    .location
                    .as_ref()
                    .expect("manifest findings have a location");
                assert_eq!(loc.file, "imsmanifest.xml", "{}", f.rule_id);
                (f.rule_id.clone(), loc.line)
            })
            .collect()
    }

    /// Parse and inventory `xml` against a package holding only `index.html`.
    fn all_findings(xml: &str) -> Vec<Finding> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html/>").unwrap();
        let (manifest, mut findings) = parse(xml);
        findings.extend(check_file_inventory(&manifest.unwrap(), dir.path()));
        findings
    }

    fn expect(pairs: &[(&str, u32)]) -> Vec<(String, Option<u32>)> {
        pairs
            .iter()
            .map(|(r, l)| (r.to_string(), Some(*l)))
            .collect()
    }

    #[test]
    fn scorm_12_findings_point_at_their_manifest_lines() {
        let findings = all_findings(LINES_12);
        assert_eq!(
            rule_lines(&findings),
            expect(&[
                (RULE_MISSING_IDENTIFIER, 15),
                (RULE_DANGLING_DEFAULT_ORG, 3),
                (RULE_DUPLICATE_IDENTIFIER, 12),
                (RULE_DANGLING_IDENTIFIERREF, 6),
                (RULE_MISSING_HREF, 23),
                (RULE_MISSING_FILE, 21),
            ])
        );
        let dup = findings
            .iter()
            .find(|f| f.rule_id == RULE_DUPLICATE_IDENTIFIER)
            .unwrap();
        assert!(
            dup.message.contains("used 2 times (lines 6, 12)"),
            "{}",
            dup.message
        );
    }

    #[test]
    fn scorm_2004_findings_point_at_their_manifest_lines() {
        let findings = all_findings(LINES_2004);
        assert_eq!(
            rule_lines(&findings),
            expect(&[
                (RULE_MISSING_IDENTIFIER, 26),
                (RULE_DUPLICATE_IDENTIFIER, 27),
                (RULE_DANGLING_IDENTIFIERREF, 12),
                (RULE_MISSING_HREF, 24),
                (RULE_MISSING_FILE, 21),
            ])
        );
        let dup = &findings[1];
        assert!(
            dup.message.contains("used 2 times (lines 21, 27)"),
            "{}",
            dup.message
        );
    }

    /// Re-encode `xml` (declaring `label`) as UTF-16 bytes, with or without a BOM.
    fn utf16_bytes(xml: &str, big_endian: bool, bom: bool) -> Vec<u8> {
        let label = if big_endian { "UTF-16BE" } else { "UTF-16LE" };
        let text = xml.replacen("encoding=\"UTF-8\"", &format!("encoding=\"{label}\""), 1);
        let mut out = Vec::new();
        if bom {
            out.extend_from_slice(if big_endian {
                &[0xFE, 0xFF]
            } else {
                &[0xFF, 0xFE]
            });
        }
        for unit in text.encode_utf16() {
            out.extend_from_slice(&if big_endian {
                unit.to_be_bytes()
            } else {
                unit.to_le_bytes()
            });
        }
        out
    }

    #[test]
    fn utf16_manifests_give_the_same_lines_as_utf8_ones() {
        for xml in [LINES_12, LINES_2004] {
            let want = rule_lines(&all_findings(xml));
            for (big_endian, bom) in [(false, true), (true, true), (false, false), (true, false)] {
                let decoded = crate::xmltext::decode(&utf16_bytes(xml, big_endian, bom), true)
                    .expect("UTF-16 decodes");
                assert_ne!(decoded.encoding, crate::xmltext::Encoding::Utf8);
                assert_eq!(
                    rule_lines(&all_findings(&decoded.text)),
                    want,
                    "big_endian={big_endian} bom={bom}"
                );
            }
        }
    }

    #[test]
    fn crlf_and_cr_line_endings_give_the_same_lines() {
        for xml in [LINES_12, LINES_2004] {
            let want = rule_lines(&all_findings(xml));
            for ending in ["\r\n", "\r"] {
                let converted = xml.replace('\n', ending);
                assert_eq!(rule_lines(&all_findings(&converted)), want, "{ending:?}");
            }
        }
    }

    #[test]
    fn malformed_xml_points_at_the_broken_line_with_any_line_ending() {
        // Line 4 closes <organization> with </organizations>.
        let xml = "<?xml version=\"1.0\"?>\n<manifest>\n  <organizations><organization identifier=\"o\">\n  </organizations>\n</manifest>\n";
        for ending in ["\n", "\r\n", "\r"] {
            let (_, findings) = parse(&xml.replace('\n', ending));
            assert_eq!(
                rule_lines(&findings),
                expect(&[(RULE_MALFORMED_XML, 4)]),
                "{ending:?}"
            );
        }
        // A non-ASCII title before the break on the same line doesn't shift it.
        let wide = "<manifest>\r<organizations>\r<organization identifier=\"o\"><title>Café ☕</title></organizations>\r</manifest>";
        assert_eq!(
            rule_lines(&parse(wide).1),
            expect(&[(RULE_MALFORMED_XML, 3)])
        );
    }

    #[test]
    fn findings_about_something_missing_point_at_its_parent() {
        // No <organizations>: the finding points at the <manifest> start tag (line 2).
        let xml =
            "<?xml version=\"1.0\"?>\n<manifest identifier=\"m\">\n  <resources/>\n</manifest>";
        assert_eq!(
            rule_lines(&parse(xml).1),
            expect(&[(RULE_MISSING_ORGANIZATIONS, 2)])
        );
        // A root that isn't <manifest> points at that root.
        let xml = "<?xml version=\"1.0\"?>\n\n<package/>";
        assert_eq!(rule_lines(&parse(xml).1), expect(&[(RULE_NO_MANIFEST, 3)]));
    }

    #[test]
    fn undeclared_namespace_points_at_the_manifest_tag_where_the_fix_goes() {
        // Recovery injects declarations into the root tag; lines must not move.
        let xml = "<?xml version=\"1.0\"?>\n<!-- a comment -->\n<manifest identifier=\"m\">\n  <organizations default=\"o\"><organization identifier=\"o\">\n    <item identifier=\"i\" identifierref=\"nowhere\"><adlcp:masteryscore>80</adlcp:masteryscore></item>\n  </organization></organizations>\n  <resources/>\n</manifest>";
        assert_eq!(
            rule_lines(&parse(xml).1),
            expect(&[(RULE_UNDECLARED_NS, 3), (RULE_DANGLING_IDENTIFIERREF, 5)])
        );
    }

    #[test]
    fn encoding_mismatch_points_at_the_declaration_line() {
        let bytes = b"<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n<manifest/>";
        let decoded = crate::xmltext::decode(bytes, true).unwrap();
        let finding = check_encoding(&decoded).expect("a mismatch");
        assert_eq!(finding.location, Some(Location::line("imsmanifest.xml", 1)));
    }
}
