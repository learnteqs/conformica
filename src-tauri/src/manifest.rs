//! SCORM manifest parsing and static validation (FR-VAL-01/02/03): parse
//! `imsmanifest.xml` into an organizations → items → resources tree with launch
//! URLs, reporting findings in one pass (never aborting on the first issue).
//! roxmltree gives a read-only DOM; elements/attributes are matched by *local*
//! name so the namespace prefixes (imscp/adlcp/imsss) don't matter.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use roxmltree::{Document, Node};
use serde::Serialize;

use crate::findings::{Finding, Location, Severity};
use crate::ingest::ScormVersion;

const CAM: &str = "[SCORM12]/[SCORM2004] CAM";

/// `imsmanifest.xml` is not well-formed XML.
pub const RULE_MALFORMED_XML: &str = "VAL-MALFORMED-XML";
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Manifest {
    pub identifier: Option<String>,
    pub version: ScormVersion,
    pub default_organization: Option<String>,
    pub organizations: Vec<Organization>,
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Organization {
    pub identifier: String,
    pub title: Option<String>,
    pub items: Vec<Item>,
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
    pub items: Vec<Item>,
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
}

/// Parse `imsmanifest.xml` into a [`Manifest`] tree plus parse-level findings.
/// Structural validation (dangling refs, duplicate ids, file inventory, …) is
/// layered on top of this tree in the following steps.
pub fn parse(xml: &str) -> (Option<Manifest>, Vec<Finding>) {
    let mut findings = Vec::new();

    let doc = match Document::parse(xml) {
        Ok(doc) => doc,
        Err(err) => {
            findings.push(
                Finding::new(
                    RULE_MALFORMED_XML,
                    Severity::Error,
                    format!("imsmanifest.xml is not well-formed XML: {err}"),
                )
                .with_location(Location::file("imsmanifest.xml"))
                .with_citation(CAM),
            );
            return (None, findings);
        }
    };

    let manifest_el = doc.root_element();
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
            .with_location(Location::file("imsmanifest.xml"))
            .with_citation(CAM),
        );
        return (None, findings);
    }

    let manifest_base = attr(manifest_el, "base");

    // Resources first so items can resolve their launch URLs against them.
    let mut resources = Vec::new();
    if let Some(resources_el) = first_child(manifest_el, "resources") {
        let resources_base = attr(resources_el, "base");
        for res_el in children(resources_el, "resource") {
            resources.push(parse_resource(
                res_el,
                manifest_base.as_deref(),
                resources_base.as_deref(),
            ));
        }
    }

    let organizations_present = first_child(manifest_el, "organizations").is_some();
    let mut organizations = Vec::new();
    let mut default_organization = None;
    if let Some(orgs_el) = first_child(manifest_el, "organizations") {
        default_organization = attr(orgs_el, "default");
        for org_el in children(orgs_el, "organization") {
            organizations.push(parse_organization(org_el, &resources));
        }
    }

    let manifest = Manifest {
        identifier: attr(manifest_el, "identifier"),
        version: crate::ingest::detect_scorm_version(xml),
        default_organization,
        organizations,
        resources,
    };
    findings.extend(validate(&manifest, organizations_present));
    (Some(manifest), findings)
}

/// Structural validation over the parsed tree, emitted in a fixed, stable order
/// so findings are byte-reproducible (FR-VAL-07). Never aborts early.
fn validate(manifest: &Manifest, organizations_present: bool) -> Vec<Finding> {
    let mut findings = Vec::new();

    if !organizations_present {
        findings.push(structural(
            RULE_MISSING_ORGANIZATIONS,
            "manifest has no <organizations> element".to_string(),
        ));
    }

    // Duplicate identifiers — organizations, items, and resources share one
    // identifier namespace. BTreeMap keeps the reported order stable.
    let mut ids: Vec<&str> = Vec::new();
    for org in &manifest.organizations {
        ids.push(&org.identifier);
        collect_item_ids(&org.items, &mut ids);
    }
    for res in &manifest.resources {
        ids.push(&res.identifier);
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for id in ids {
        if !id.is_empty() {
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    for (id, count) in counts {
        if count > 1 {
            findings.push(structural(
                RULE_DUPLICATE_IDENTIFIER,
                format!("identifier '{id}' is used {count} times; identifiers must be unique"),
            ));
        }
    }

    // Dangling identifierref / missing href, walked in tree order.
    for org in &manifest.organizations {
        validate_items(&org.items, &manifest.resources, &mut findings);
    }

    findings
}

fn structural(rule: &str, message: String) -> Finding {
    Finding::new(rule, Severity::Error, message)
        .with_location(Location::file("imsmanifest.xml"))
        .with_citation(CAM)
}

fn collect_item_ids<'a>(items: &'a [Item], out: &mut Vec<&'a str>) {
    for item in items {
        out.push(&item.identifier);
        collect_item_ids(&item.items, out);
    }
}

fn validate_items(items: &[Item], resources: &[Resource], findings: &mut Vec<Finding>) {
    for item in items {
        if let Some(ref_id) = &item.identifierref {
            match resources.iter().find(|r| &r.identifier == ref_id) {
                None => findings.push(structural(
                    RULE_DANGLING_IDENTIFIERREF,
                    format!(
                        "item '{}' references resource '{ref_id}', which does not exist",
                        item.identifier
                    ),
                )),
                Some(res) if res.href.is_none() => findings.push(structural(
                    RULE_MISSING_HREF,
                    format!(
                        "item '{}' is launchable but resource '{ref_id}' has no href",
                        item.identifier
                    ),
                )),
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
    let mut referenced: BTreeSet<String> = BTreeSet::new();

    for res in &manifest.resources {
        let mut paths: Vec<&str> = Vec::new();
        if let Some(href) = res.href.as_deref() {
            paths.push(href);
        }
        for file in &res.files {
            paths.push(file);
        }
        for path in paths {
            let rel = resolve_path(res.xml_base.as_deref(), path);
            if rel.is_empty() {
                continue;
            }
            let present = root.join(&rel).is_file();
            referenced.insert(rel.clone());
            if !present {
                findings.push(
                    Finding::new(
                        RULE_MISSING_FILE,
                        Severity::Error,
                        format!(
                            "resource '{}' references '{rel}', which is not in the package",
                            res.identifier
                        ),
                    )
                    .with_location(Location::file(rel))
                    .with_citation(CAM),
                );
            }
        }
    }

    let mut on_disk = Vec::new();
    collect_files(root, root, &mut on_disk);
    on_disk.sort();
    for rel in on_disk {
        if rel == "imsmanifest.xml" || referenced.contains(&rel) {
            continue;
        }
        findings.push(
            Finding::new(
                RULE_UNREFERENCED_FILE,
                Severity::Info,
                format!("file '{rel}' is present but not referenced by the manifest"),
            )
            .with_location(Location::file(rel)),
        );
    }

    findings
}

/// Resolve a resource-relative href against its effective xml:base into a
/// forward-slash path relative to the package root; query/fragment stripped.
fn resolve_path(base: Option<&str>, href: &str) -> String {
    let href = href.split(['?', '#']).next().unwrap_or(href);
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
) -> Resource {
    let resource_base = attr(el, "base");
    let xml_base = join_bases(&[manifest_base, resources_base, resource_base.as_deref()]);
    Resource {
        identifier: attr(el, "identifier").unwrap_or_default(),
        kind: attr(el, "type"),
        scorm_type: attr(el, "scormtype").as_deref().map(parse_scorm_type),
        href: attr(el, "href"),
        xml_base,
        files: children(el, "file")
            .into_iter()
            .filter_map(|f| attr(f, "href"))
            .collect(),
    }
}

fn parse_organization(el: Node<'_, '_>, resources: &[Resource]) -> Organization {
    Organization {
        identifier: attr(el, "identifier").unwrap_or_default(),
        title: child_text(el, "title"),
        items: children(el, "item")
            .into_iter()
            .map(|i| parse_item(i, resources))
            .collect(),
    }
}

fn parse_item(el: Node<'_, '_>, resources: &[Resource]) -> Item {
    let identifierref = attr(el, "identifierref");
    let parameters = attr(el, "parameters");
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
        identifier: attr(el, "identifier").unwrap_or_default(),
        title: child_text(el, "title"),
        identifierref,
        parameters,
        launch_url,
        sequencing: parse_sequencing(el),
        items: children(el, "item")
            .into_iter()
            .map(|i| parse_item(i, resources))
            .collect(),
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

fn parse_bool_attr(node: Node<'_, '_>, local: &str) -> Option<bool> {
    match attr(node, local)?.trim().to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn build_launch_url(base: Option<&str>, href: &str, parameters: Option<&str>) -> String {
    let mut url = String::new();
    if let Some(base) = base.filter(|b| !b.is_empty()) {
        url.push_str(base);
        if !url.ends_with('/') {
            url.push('/');
        }
    }
    url.push_str(href);
    if let Some(parameters) = parameters {
        // CAM: item parameters carry their own leading `?`/`&`.
        url.push_str(parameters);
    }
    url
}

fn parse_scorm_type(value: &str) -> ScormType {
    if value.eq_ignore_ascii_case("sco") {
        ScormType::Sco
    } else {
        ScormType::Asset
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
        assert_eq!(finding.location.as_ref().unwrap().file, "lesson.js");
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
    fn malformed_xml_is_a_finding_not_a_panic() {
        let (manifest, findings) = parse("<manifest><organizations></manifest>");
        assert!(manifest.is_none());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, RULE_MALFORMED_XML);
        assert_eq!(findings[0].severity, Severity::Error);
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
}
