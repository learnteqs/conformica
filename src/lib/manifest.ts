import type { Finding, Severity } from "./findings";

// Mirrors the Rust `manifest::*` serde shapes returned by `get_manifest`.

export type ScormType = "sco" | "asset";

export interface ControlMode {
  choice?: boolean;
  flow?: boolean;
  forward_only?: boolean;
}

export interface Sequencing {
  control_mode?: ControlMode;
  objective_ids?: string[];
  has_limit_conditions: boolean;
  has_rollup_rules: boolean;
  has_sequencing_rules: boolean;
}

export interface Item {
  identifier: string;
  title: string | null;
  identifierref: string | null;
  parameters: string | null;
  launch_url: string | null;
  sequencing: Sequencing | null;
  mastery_score?: string;
  data_from_lms?: string;
  items: Item[];
}

export interface Organization {
  identifier: string;
  title: string | null;
  items: Item[];
}

export interface Resource {
  identifier: string;
  type: string | null;
  scorm_type: ScormType | null;
  href: string | null;
  xml_base: string | null;
  files: string[];
}

export interface Manifest {
  identifier: string | null;
  default_organization: string | null;
  organizations: Organization[];
  resources: Resource[];
}

const SEVERITY_RANK: Record<Severity, number> = { error: 3, warning: 2, info: 1 };

/** The worst severity among findings anchored to `nodeId`, or null if none. */
export function nodeStatus(findings: Finding[], nodeId: string): Severity | null {
  let worst: Severity | null = null;
  for (const finding of findings) {
    if (finding.node !== nodeId) continue;
    if (worst === null || SEVERITY_RANK[finding.severity] > SEVERITY_RANK[worst]) {
      worst = finding.severity;
    }
  }
  return worst;
}

/** Findings anchored to a given node, for the node-detail panel (FR-UI-01). */
export function findingsForNode(findings: Finding[], nodeId: string): Finding[] {
  return findings.filter((finding) => finding.node === nodeId);
}

/** A one-line summary of a parsed sequencing block for the node detail. */
export function sequencingSummary(seq: Sequencing): string {
  const parts: string[] = [];
  if (seq.control_mode) {
    const { choice, flow, forward_only } = seq.control_mode;
    const flags = [
      choice ? "choice" : null,
      flow ? "flow" : null,
      forward_only ? "forwardOnly" : null,
    ].filter(Boolean);
    if (flags.length) parts.push(flags.join(", "));
  }
  if (seq.objective_ids?.length) parts.push(`${seq.objective_ids.length} objective(s)`);
  if (seq.has_limit_conditions) parts.push("limit conditions");
  if (seq.has_rollup_rules) parts.push("rollup rules");
  if (seq.has_sequencing_rules) parts.push("sequencing rules");
  return parts.length ? parts.join(" · ") : "present";
}
