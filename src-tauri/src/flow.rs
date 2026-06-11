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
/// order, `previous` iff not first, `choice` is valid for every launchable item
/// (any position), and `jump` is never valid (not implemented). An item not in the
/// flow (no current launch, or an unknown id) yields `continue`/`previous` false —
/// Conformica won't claim a step it can't take — while `choice` still lists every
/// launchable item, since a choice target is absolute and doesn't depend on where
/// you are.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NavValidity {
    /// `request_valid.continue`.
    #[serde(rename = "continue")]
    pub continue_: bool,
    /// `request_valid.previous`.
    pub previous: bool,
    /// The launchable item ids that are valid `choice` targets (all of them, in flow
    /// order). The wrapper sets `request_valid.choice.{id}` for each.
    pub choice: Vec<String>,
}

/// Compute the truthful nav validity for `current_id` against the flow model.
pub fn nav_validity(manifest: &Manifest, current_id: &str) -> NavValidity {
    let items = flow_items(manifest);
    let choice = items.iter().map(|i| i.identifier.clone()).collect();
    let pos = items.iter().position(|i| i.identifier == current_id);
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
    // A choice target is absolute — it doesn't depend on the current position, and
    // is valid iff the target is a launchable item (containers aren't in `items`).
    if let Some(target_id) = parse_choice_target(request) {
        return items.into_iter().find(|i| i.identifier == target_id);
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
            items: Vec::new(),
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
            items: children,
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
            }],
            resources: Vec::new(),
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
        });
        m.default_organization = Some("ORG2".to_string());
        assert_eq!(ids(&flow_items(&m)), vec!["y", "z"]);
        // A dangling default falls back to the first organization.
        m.default_organization = Some("nope".to_string());
        assert_eq!(ids(&flow_items(&m)), vec!["x"]);
    }
}
