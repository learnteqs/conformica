//! Flow-only multi-SCO navigation (FR-S20-07) and the truthful
//! `adl.nav.request_valid.*` it implies (FR-S20-06).
//!
//! Phase 1 navigates the launchable items LINEARLY in tree order — it does NOT
//! execute IMS Simple Sequencing (rollup, sequencing rules, limit conditions, or
//! control-mode enforcement; FR-S20-08, for which the report carries the explicit
//! "not exercised" notice). In this flow-only model: `continue` steps to the next
//! launchable item, `previous` to the prior, and `choice` jumps to any launchable
//! item by id. This module is the single source of that model — `nav_validity` is
//! what `adl.nav.request_valid.*` must answer (so the LMS side never lies about a
//! navigation it can't perform — Prime Directive 1), and `resolve_nav` is what the
//! inspector launches in response to a content nav request. The two agree by
//! construction (a request is valid iff it resolves), asserted in the tests.

use serde::Serialize;

use crate::manifest::{Item, LaunchTarget, Manifest};

/// One launchable unit in flow order: its item identifier (the nav key), title, and
/// how to launch it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlowItem {
    pub identifier: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub target: LaunchTarget,
}

/// The flattened, tree-order list of launchable items the flow walks: the default
/// organization (or the first if `default` is absent/dangling), depth-first
/// pre-order — the same order [`crate::manifest::default_launch`] takes its first
/// from. Container (non-launchable) items contribute no entry but their children
/// stay in order. This list IS the navigation model.
pub fn flow_items(manifest: &Manifest) -> Vec<FlowItem> {
    let org = manifest
        .default_organization
        .as_deref()
        .and_then(|id| manifest.organizations.iter().find(|o| o.identifier == id))
        .or_else(|| manifest.organizations.first());
    let mut out = Vec::new();
    if let Some(org) = org {
        collect(&org.items, &mut out);
    }
    out
}

fn collect(items: &[Item], out: &mut Vec<FlowItem>) {
    for item in items {
        if let Some(target) = LaunchTarget::of(item) {
            out.push(FlowItem {
                identifier: item.identifier.clone(),
                title: item.title.clone(),
                target,
            });
        }
        collect(&item.items, out);
    }
}

/// Truthful `adl.nav.request_valid.*` for the currently-launched item (FR-S20-06),
/// in the flow-only model: `continue` is valid iff the item is not last in flow
/// order, `previous` iff not first, `choice` is valid for every DETERMINATE
/// launchable item (exactly one non-empty id; any position), and `jump` is never
/// valid (not implemented). An item not in the flow (no current launch, an unknown,
/// or an ambiguous/duplicated id) yields `continue`/`previous` false — Conformica
/// won't claim a step it can't place — while `choice` lists the determinate
/// launchable ids, since a choice target is absolute and doesn't depend on where
/// you are.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NavValidity {
    /// `request_valid.continue`.
    #[serde(rename = "continue")]
    pub continue_: bool,
    /// `request_valid.previous`.
    pub previous: bool,
    /// The DETERMINATE launchable item ids that are valid `choice` targets (each
    /// names exactly one launchable item; empty/duplicated ids are excluded). The
    /// wrapper sets `request_valid.choice.{id} = "true"` for each.
    pub choice: Vec<String>,
}

/// Whether `id` names exactly one launchable item — the condition under which a
/// flow position or a choice target is DETERMINATE. A missing (empty) identifier
/// names nothing; a duplicated one is a `VAL-DUPLICATE-IDENTIFIER` error and is
/// ambiguous. In both cases Conformica declines to navigate by that id rather than
/// guess a first match — so `request_valid` never claims, and `resolve_nav` never
/// performs, a navigation it cannot pin to a single unit (Prime Directive 1). (Such
/// packages already earn a manifest-validation error; the nav model simply refuses
/// to compound it with a wrong navigation.)
fn determinate(items: &[FlowItem], id: &str) -> bool {
    !id.is_empty() && items.iter().filter(|i| i.identifier == id).count() == 1
}

/// Compute the truthful nav validity for `current_id` against the flow model.
pub fn nav_validity(manifest: &Manifest, current_id: &str) -> NavValidity {
    let items = flow_items(manifest);
    // `choice` lists only DETERMINATE targets — the ids `resolve_nav` would actually
    // launch — so the valid list never claims a choice the resolver refuses (empty
    // or duplicated ids are excluded; a duplicated id appears in neither slot).
    let choice = items
        .iter()
        .map(|i| i.identifier.clone())
        .filter(|id| determinate(&items, id))
        .collect();
    // continue/previous need an unambiguous current position.
    let pos = determinate(&items, current_id)
        .then(|| items.iter().position(|i| i.identifier == current_id))
        .flatten();
    NavValidity {
        continue_: pos.is_some_and(|i| i + 1 < items.len()),
        previous: pos.is_some_and(|i| i > 0),
        choice,
    }
}

/// Resolve a content navigation request to the unit to launch next (FR-S20-07), or
/// `None` if the request is out of range, names an unknown/unlaunchable target, or
/// is not a launch-advancing request in the flow-only model (`exit`/`exitAll`/
/// `suspendAll`/`abandon`/`jump`/… end the session or aren't implemented — no
/// auto-advance). `request` is the raw `adl.nav.request` value the content wrote:
/// `"continue"`, `"previous"`, or a SCORM-2004 choice `"{target=ITEM_ID}choice"`.
pub fn resolve_nav(manifest: &Manifest, current_id: &str, request: &str) -> Option<FlowItem> {
    let items = flow_items(manifest);
    let request = request.trim();
    // A choice target is absolute — it doesn't depend on the current position — and
    // resolves iff it names exactly one launchable item (containers aren't in
    // `items`; an empty or duplicated id is not determinate).
    if let Some(target_id) = parse_choice_target(request) {
        if !determinate(&items, &target_id) {
            return None;
        }
        return items.into_iter().find(|i| i.identifier == target_id);
    }
    // continue/previous step from the current item — only if it is unambiguous.
    if !determinate(&items, current_id) {
        return None;
    }
    let pos = items.iter().position(|i| i.identifier == current_id)?;
    match request {
        "continue" => items.into_iter().nth(pos + 1),
        "previous" => pos.checked_sub(1).and_then(|p| items.into_iter().nth(p)),
        _ => None,
    }
}

/// The item id targeted by a SCORM-2004 choice request `{target=ITEM_ID}choice`, or
/// `None` for any non-choice request (including a bare `choice` with no target,
/// which names nothing to launch).
fn parse_choice_target(request: &str) -> Option<String> {
    let rest = request.strip_prefix('{')?;
    let (inside, after) = rest.split_once('}')?;
    if after.trim() != "choice" {
        return None;
    }
    let target = inside.trim().strip_prefix("target=")?;
    let target = target.trim();
    (!target.is_empty()).then(|| target.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::ScormVersion;
    use crate::manifest::{Item, Manifest, Organization};

    /// A launchable item (has a launch_url).
    fn sco(id: &str) -> Item {
        Item {
            identifier: id.to_string(),
            title: Some(id.to_uppercase()),
            identifierref: Some(format!("res-{id}")),
            parameters: None,
            launch_url: Some(format!("{id}.html")),
            sequencing: None,
            mastery_score: None,
            data_from_lms: None,
            completion_threshold: None,
            scaled_passing_score: None,
            items: Vec::new(),
            line: None,
        }
    }

    /// A container item (no launch_url) wrapping children.
    fn container(id: &str, children: Vec<Item>) -> Item {
        Item {
            identifier: id.to_string(),
            title: Some(id.to_uppercase()),
            identifierref: None,
            parameters: None,
            launch_url: None,
            sequencing: None,
            mastery_score: None,
            data_from_lms: None,
            completion_threshold: None,
            scaled_passing_score: None,
            items: children,
            line: None,
        }
    }

    fn manifest(items: Vec<Item>) -> Manifest {
        Manifest {
            identifier: Some("M".to_string()),
            version: ScormVersion::V2004 { edition: None },
            default_organization: Some("ORG".to_string()),
            organizations: vec![Organization {
                identifier: "ORG".to_string(),
                title: Some("Course".to_string()),
                items,
                line: None,
            }],
            resources: Vec::new(),
            line: None,
            organizations_line: None,
        }
    }

    fn ids(items: &[FlowItem]) -> Vec<&str> {
        items.iter().map(|i| i.identifier.as_str()).collect()
    }

    #[test]
    fn flow_items_are_launchable_in_tree_order_skipping_containers() {
        // A container wrapping two SCOs, then a top-level SCO → flow is the 3 SCOs,
        // pre-order; the container itself contributes nothing.
        let m = manifest(vec![container("blk", vec![sco("a"), sco("b")]), sco("c")]);
        assert_eq!(ids(&flow_items(&m)), vec!["a", "b", "c"]);
    }

    #[test]
    fn continue_walks_forward_previous_back_stopping_at_the_ends() {
        let m = manifest(vec![sco("a"), sco("b"), sco("c")]);
        // continue from each position.
        assert_eq!(resolve_nav(&m, "a", "continue").unwrap().identifier, "b");
        assert_eq!(resolve_nav(&m, "b", "continue").unwrap().identifier, "c");
        assert!(resolve_nav(&m, "c", "continue").is_none()); // past the end → stop
                                                             // previous from each position.
        assert!(resolve_nav(&m, "a", "previous").is_none()); // before the start → stop
        assert_eq!(resolve_nav(&m, "b", "previous").unwrap().identifier, "a");
        assert_eq!(resolve_nav(&m, "c", "previous").unwrap().identifier, "b");
    }

    #[test]
    fn choice_jumps_to_any_launchable_item_and_rejects_others() {
        let m = manifest(vec![container("blk", vec![sco("a"), sco("b")]), sco("c")]);
        // Choice to a launchable item, from anywhere.
        assert_eq!(
            resolve_nav(&m, "a", "{target=c}choice").unwrap().identifier,
            "c"
        );
        assert_eq!(
            resolve_nav(&m, "c", "{target=a}choice").unwrap().identifier,
            "a"
        );
        // A choice to the CURRENT item re-launches it (it is launchable).
        assert_eq!(
            resolve_nav(&m, "b", "{target=b}choice").unwrap().identifier,
            "b"
        );
        // Choice to a container (not launchable) or an unknown id → no launch.
        assert!(resolve_nav(&m, "a", "{target=blk}choice").is_none());
        assert!(resolve_nav(&m, "a", "{target=nope}choice").is_none());
        // A bare `choice` with no target names nothing.
        assert!(resolve_nav(&m, "a", "choice").is_none());
    }

    #[test]
    fn non_advancing_requests_do_not_launch() {
        let m = manifest(vec![sco("a"), sco("b")]);
        for req in [
            "exit",
            "exitAll",
            "suspendAll",
            "abandon",
            "jump",
            "",
            "_none_",
        ] {
            assert!(
                resolve_nav(&m, "a", req).is_none(),
                "{req} should not advance"
            );
        }
    }

    #[test]
    fn requests_tolerate_surrounding_whitespace() {
        let m = manifest(vec![sco("a"), sco("b")]);
        assert_eq!(resolve_nav(&m, "a", "  continue ").unwrap().identifier, "b");
        assert_eq!(
            resolve_nav(&m, "a", " {target=b}choice ")
                .unwrap()
                .identifier,
            "b"
        );
    }

    #[test]
    fn validity_is_flow_only_and_matches_what_resolves() {
        let m = manifest(vec![sco("a"), sco("b"), sco("c")]);
        let all = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        let first = nav_validity(&m, "a");
        assert!(!first.previous && first.continue_);
        let mid = nav_validity(&m, "b");
        assert!(mid.previous && mid.continue_);
        let last = nav_validity(&m, "c");
        assert!(last.previous && !last.continue_);
        // choice lists every launchable item, regardless of position.
        assert_eq!(first.choice, all);
        assert_eq!(last.choice, all);

        // The contract the truthfulness rests on: a continue/previous is valid IFF
        // it resolves to a launch — so request_valid can never claim a step the
        // resolver won't perform (FR-S20-06 / Prime Directive 1).
        for id in ["a", "b", "c"] {
            let v = nav_validity(&m, id);
            assert_eq!(v.continue_, resolve_nav(&m, id, "continue").is_some());
            assert_eq!(v.previous, resolve_nav(&m, id, "previous").is_some());
            for target in &v.choice {
                assert!(resolve_nav(&m, id, &format!("{{target={target}}}choice")).is_some());
            }
        }
    }

    #[test]
    fn a_single_sco_course_has_no_valid_flow_navigation() {
        let m = manifest(vec![sco("only")]);
        let v = nav_validity(&m, "only");
        assert!(!v.continue_ && !v.previous);
        assert_eq!(v.choice, vec!["only".to_string()]); // choice to itself is valid
        assert!(resolve_nav(&m, "only", "continue").is_none());
        assert!(resolve_nav(&m, "only", "previous").is_none());
    }

    #[test]
    fn an_unknown_current_item_yields_no_continue_or_previous_but_choice_still_lists_all() {
        let m = manifest(vec![sco("a"), sco("b")]);
        let v = nav_validity(&m, "ghost");
        assert!(!v.continue_ && !v.previous);
        assert_eq!(v.choice, vec!["a".to_string(), "b".to_string()]);
        // continue/previous from an unknown position can't resolve…
        assert!(resolve_nav(&m, "ghost", "continue").is_none());
        // …but an absolute choice still works.
        assert_eq!(
            resolve_nav(&m, "ghost", "{target=b}choice")
                .unwrap()
                .identifier,
            "b"
        );
    }

    #[test]
    fn flow_uses_the_default_organization_then_falls_back_to_the_first() {
        // Two orgs; default points at the second.
        let mut m = manifest(vec![sco("x")]);
        m.organizations.push(Organization {
            identifier: "ORG2".to_string(),
            title: None,
            items: vec![sco("y"), sco("z")],
            line: None,
        });
        m.default_organization = Some("ORG2".to_string());
        assert_eq!(ids(&flow_items(&m)), vec!["y", "z"]);
        // A dangling default falls back to the first organization.
        m.default_organization = Some("nope".to_string());
        assert_eq!(ids(&flow_items(&m)), vec!["x"]);
    }

    // ── Adversarial-review regressions: only DETERMINATE ids navigate ──────────

    #[test]
    fn an_empty_choice_target_is_not_listed_as_valid() {
        // A launchable item with a MISSING identifier (id "") — already a
        // VAL-MISSING-IDENTIFIER error — names nothing the resolver can launch, so it
        // must NOT appear in request_valid.choice, or validity would claim a choice
        // the resolver refuses (the invariant break the adversarial review caught;
        // the consistency test missed it because `sco()` only builds non-empty ids).
        let m = manifest(vec![sco(""), sco("b")]);
        let v = nav_validity(&m, "b");
        assert_eq!(v.choice, vec!["b".to_string()]); // "" excluded
        assert!(resolve_nav(&m, "b", "{target=}choice").is_none());
        // The invariant: every id validity lists actually resolves.
        for id in &v.choice {
            assert!(resolve_nav(&m, "b", &format!("{{target={id}}}choice")).is_some());
        }
    }

    #[test]
    fn duplicate_identifiers_refuse_navigation_rather_than_guessing() {
        // A VAL-DUPLICATE-IDENTIFIER package: "a" reused at the start and the end.
        // First-match position() would invert continue/previous for the LAST "a" and
        // auto-advance to the wrong SCO; the model instead refuses to navigate by an
        // ambiguous id rather than compound an already-flagged manifest with a wrong
        // navigation (Prime Directive 1).
        let m = manifest(vec![sco("a"), sco("b"), sco("a")]);
        let v = nav_validity(&m, "a");
        assert!(!v.continue_ && !v.previous); // ambiguous current → no step
        assert_eq!(v.choice, vec!["b".to_string()]); // "a" (duplicated) not choosable
        assert!(resolve_nav(&m, "a", "continue").is_none());
        assert!(resolve_nav(&m, "a", "previous").is_none());
        assert!(resolve_nav(&m, "a", "{target=a}choice").is_none());
        // The unambiguous neighbour still navigates.
        assert_eq!(
            resolve_nav(&m, "b", "{target=b}choice").unwrap().identifier,
            "b"
        );
        // validity ↔ resolve stay consistent across the duplicated keyspace.
        assert_eq!(v.continue_, resolve_nav(&m, "a", "continue").is_some());
        assert_eq!(v.previous, resolve_nav(&m, "a", "previous").is_some());
    }

    #[test]
    fn the_three_sco_fixture_walks_in_tree_order() {
        // Ties the committed FR-S20-07 fixture (fixtures/scorm2004/multi-sco) to the
        // flow model, headless: the manifest parses to three SCOs in order, validity
        // is truthful at each position, and continue walks 1→2→3 then stops. The
        // end-to-end webview walk (the SCOs requesting continue, the inspector
        // auto-launching) is an on-device smoke; this pins the model it rests on.
        let xml = std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../fixtures/scorm2004/multi-sco/imsmanifest.xml"),
        )
        .expect("read the multi-sco fixture manifest");
        let (manifest, _) = crate::manifest::parse(&xml);
        let m = manifest.expect("the fixture manifest parses");
        assert_eq!(ids(&flow_items(&m)), vec!["sco-1", "sco-2", "sco-3"]);

        // request_valid is truthful at the ends and the middle.
        assert!(!nav_validity(&m, "sco-1").previous && nav_validity(&m, "sco-1").continue_);
        let mid = nav_validity(&m, "sco-2");
        assert!(mid.previous && mid.continue_);
        assert!(nav_validity(&m, "sco-3").previous && !nav_validity(&m, "sco-3").continue_);

        // continue walks the course end to end, then stops at the last SCO.
        assert_eq!(
            resolve_nav(&m, "sco-1", "continue").unwrap().identifier,
            "sco-2"
        );
        assert_eq!(
            resolve_nav(&m, "sco-2", "continue").unwrap().identifier,
            "sco-3"
        );
        assert!(resolve_nav(&m, "sco-3", "continue").is_none());
    }
}
