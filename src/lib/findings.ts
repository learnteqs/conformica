export type Severity = "error" | "warning" | "info";

/** Who a finding attributes the fault to (FR-CNF-04). */
export type Attribution = "content" | "package" | "environment";

export interface FindingLocation {
  file: string;
  line?: number;
}

export interface Finding {
  rule_id: string;
  severity: Severity;
  /** Fault attribution (FR-CNF-04); defaults to "content" for older payloads. */
  attribution?: Attribution;
  message: string;
  location?: FindingLocation;
  citation?: string;
  /** Identifier of the manifest node this finding is about (FR-UI-01). */
  node?: string;
  /** seq of the session event that triggered this finding, for the jump-link to
   * the offending API call (FR-UI-04). Absent for static findings. */
  event_seq?: number;
}

/** Result of the `load_package` IPC command — package identity + findings. */
export interface LoadResult {
  name: string;
  sha256: string;
  label: string | null;
  format: unknown | null;
  findings: Finding[];
}

export interface FindingCounts {
  error: number;
  warning: number;
  info: number;
}

export function summarizeFindings(findings: Finding[]): FindingCounts {
  const counts: FindingCounts = { error: 0, warning: 0, info: 0 };
  for (const finding of findings) {
    counts[finding.severity] += 1;
  }
  return counts;
}

/** A short human summary like "2 errors, 1 warning", or "no findings". */
export function describeFindings(findings: Finding[]): string {
  const counts = summarizeFindings(findings);
  const parts: string[] = [];
  if (counts.error) parts.push(`${counts.error} error${counts.error === 1 ? "" : "s"}`);
  if (counts.warning)
    parts.push(`${counts.warning} warning${counts.warning === 1 ? "" : "s"}`);
  if (counts.info) parts.push(`${counts.info} info`);
  return parts.length ? parts.join(", ") : "no findings";
}
