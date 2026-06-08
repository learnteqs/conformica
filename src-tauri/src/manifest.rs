//! SCORM manifest parsing and static validation (FR-VAL-01/02/03): parse
//! `imsmanifest.xml` into an organizations → items → resources tree with launch
//! URLs, reporting findings in one pass (never aborting on the first issue).
//! roxmltree gives a read-only DOM; elements/attributes are matched by *local*
//! name so the namespace prefixes (imscp/adlcp/imsss) don't matter.

use roxmltree::{Document, Node};
use serde::Serialize;

use crate::findings::{Finding, Location, Severity};
use crate::ingest::ScormVersion;

const CAM: &str = "[SCORM12]/[SCORM2004] CAM";

/// `imsmanifest.xml` is not well-formed XML.
pub const RULE_MALFORMED_XML: &str = "VAL-MALFORMED-XML";
/// The document root element is not `<manifest>`.
pub const RULE_NO_MANIFEST: &str = "VAL-NO-MANIFEST";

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
    /// Whether `<imsss:sequencing>` is attached. Parsed for display only;
    /// executing sequencing is out of scope (FR-S20-08).
    pub has_sequencing: bool,
    pub items: Vec<Item>,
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
    (Some(manifest), findings)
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
        has_sequencing: first_child(el, "sequencing").is_some(),
        items: children(el, "item")
            .into_iter()
            .map(|i| parse_item(i, resources))
            .collect(),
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
