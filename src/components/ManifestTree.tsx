import { useState } from "react";
import type { Finding, Severity } from "../lib/findings";
import type { LaunchTarget } from "../lib/launch";
import {
  findingsForNode,
  nodeStatus,
  sequencingSummary,
  type Item,
  type Manifest,
  type Organization,
  type Resource,
} from "../lib/manifest";

type Selected =
  | { kind: "org"; node: Organization }
  | { kind: "item"; node: Item }
  | { kind: "resource"; node: Resource };

interface Props {
  manifest: Manifest;
  findings: Finding[];
  onLaunch: (target: LaunchTarget) => void;
}

/**
 * Package/manifest tree (FR-UI-01): organizations → items → resources with type
 * badges, launchability, per-node validation status, click-to-launch, and a
 * detail panel (metadata + the node's findings) on selection.
 */
export function ManifestTree({ manifest, findings, onLaunch }: Props) {
  const [selected, setSelected] = useState<Selected | null>(null);

  return (
    <div className="tree">
      <ul className="tree__list">
        {manifest.organizations.map((org, idx) => (
          <li key={org.identifier || `org-${idx}`}>
            <NodeRow
              badge="ORG"
              label={org.title ?? org.identifier ?? "(no id)"}
              status={nodeStatus(findings, org.identifier)}
              selected={selected?.kind === "org" && selected.node === org}
              onSelect={() => setSelected({ kind: "org", node: org })}
            />
            <ItemList
              items={org.items}
              depth={1}
              findings={findings}
              selected={selected}
              onSelect={setSelected}
              onLaunch={onLaunch}
            />
          </li>
        ))}
        {manifest.resources.length > 0 && (
          <li>
            <div className="tree__group">Resources</div>
            <ul className="tree__list">
              {manifest.resources.map((res, idx) => (
                <li key={res.identifier || `res-${idx}`}>
                  <NodeRow
                    badge={res.scorm_type ? res.scorm_type.toUpperCase() : "RES"}
                    label={res.href ?? res.identifier ?? "(no id)"}
                    status={nodeStatus(findings, res.identifier)}
                    selected={selected?.kind === "resource" && selected.node === res}
                    onSelect={() => setSelected({ kind: "resource", node: res })}
                  />
                </li>
              ))}
            </ul>
          </li>
        )}
      </ul>
      {selected && <NodeDetail selected={selected} findings={findings} onLaunch={onLaunch} />}
    </div>
  );
}

function ItemList({
  items,
  depth,
  findings,
  selected,
  onSelect,
  onLaunch,
}: {
  items: Item[];
  depth: number;
  findings: Finding[];
  selected: Selected | null;
  onSelect: (s: Selected) => void;
  onLaunch: (target: LaunchTarget) => void;
}) {
  if (items.length === 0) return null;
  return (
    <ul className="tree__list">
      {items.map((item, idx) => {
        const url = item.launch_url;
        return (
          <li key={item.identifier || `item-${depth}-${idx}`}>
            <NodeRow
              badge="ITEM"
              label={item.title ?? item.identifier ?? "(no id)"}
              status={nodeStatus(findings, item.identifier)}
              selected={selected?.kind === "item" && selected.node === item}
              depth={depth}
              onSelect={() => onSelect({ kind: "item", node: item })}
              onLaunch={
                url
                  ? () =>
                      onLaunch({
                        identifier: item.identifier,
                        url,
                        mastery_score: item.mastery_score,
                        data_from_lms: item.data_from_lms,
                      })
                  : undefined
              }
            />
            <ItemList
              items={item.items}
              depth={depth + 1}
              findings={findings}
              selected={selected}
              onSelect={onSelect}
              onLaunch={onLaunch}
            />
          </li>
        );
      })}
    </ul>
  );
}

function NodeRow({
  badge,
  label,
  status,
  selected,
  depth = 0,
  onSelect,
  onLaunch,
}: {
  badge: string;
  label: string;
  status: Severity | null;
  selected: boolean;
  depth?: number;
  onSelect: () => void;
  onLaunch?: () => void;
}) {
  return (
    <div
      className={`tree__row${selected ? " tree__row--selected" : ""}`}
      style={{ paddingLeft: `${depth * 14 + 6}px` }}
    >
      <button className="tree__node" onClick={onSelect} type="button">
        <span className={`tree__badge tree__badge--${badge.toLowerCase()}`}>{badge}</span>
        <span className="tree__label">{label}</span>
        {status && <span className={`tree__dot tree__dot--${status}`} title={status} />}
      </button>
      {onLaunch && (
        <button className="tree__launch" title="Launch" onClick={onLaunch} type="button">
          ▶
        </button>
      )}
    </div>
  );
}

function NodeDetail({
  selected,
  findings,
  onLaunch,
}: {
  selected: Selected;
  findings: Finding[];
  onLaunch: (target: LaunchTarget) => void;
}) {
  const own = findingsForNode(findings, selected.node.identifier);
  return (
    <div className="tree__detail">
      <dl className="pkg">
        <dt>Identifier</dt>
        <dd>{selected.node.identifier || "—"}</dd>
        {selected.kind !== "resource" && (
          <>
            <dt>Title</dt>
            <dd>{selected.node.title ?? "—"}</dd>
          </>
        )}
        {selected.kind === "item" && <ItemDetail item={selected.node} onLaunch={onLaunch} />}
        {selected.kind === "resource" && <ResourceDetail resource={selected.node} />}
      </dl>
      {own.length > 0 && (
        <ul className="findings">
          {own.map((finding, index) => (
            <li key={index} className={`finding finding--${finding.severity}`}>
              <span className="finding__rule">{finding.rule_id}</span>
              <span className="finding__msg">{finding.message}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function ItemDetail({
  item,
  onLaunch,
}: {
  item: Item;
  onLaunch: (target: LaunchTarget) => void;
}) {
  const url = item.launch_url;
  return (
    <>
      <dt>Launch</dt>
      <dd>
        {url ? (
          <button
            className="tree__launch-text"
            type="button"
            onClick={() =>
              onLaunch({
                identifier: item.identifier,
                url,
                mastery_score: item.mastery_score,
                data_from_lms: item.data_from_lms,
              })
            }
          >
            ▶ {url}
          </button>
        ) : (
          "container (not launchable)"
        )}
      </dd>
      {item.parameters && (
        <>
          <dt>Parameters</dt>
          <dd>{item.parameters}</dd>
        </>
      )}
      {item.sequencing && (
        <>
          <dt>Sequencing</dt>
          <dd>{sequencingSummary(item.sequencing)}</dd>
        </>
      )}
    </>
  );
}

function ResourceDetail({ resource }: { resource: Resource }) {
  return (
    <>
      <dt>Type</dt>
      <dd>{resource.scorm_type ?? resource.type ?? "—"}</dd>
      <dt>href</dt>
      <dd>{resource.href ?? "—"}</dd>
      <dt>Files</dt>
      <dd>{resource.files.length}</dd>
    </>
  );
}
