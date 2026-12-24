// The per-session history (FR-SES-04), mirroring the Rust `SessionHistoryEntry`
// from get_session_history. Rust owns the per-session verdicts; this is the view's
// type plus pure label helpers (unit-tested independently of the UI).

import type { VerdictTier } from "./verdict";

/** Cheap, deterministic derivations from a session's event log (Rust `SessionSummary`). */
export interface SessionSummary {
  call_count: number;
  first_seq: number;
  last_seq: number;
  initialized: boolean;
  terminated: boolean;
  abnormal: boolean;
}

/** One session in the history switcher: its summary, the verdict tier it would
 * headline (package-static ∪ this session's runtime ∪ any truncation), this run's
 * own finding counts, and whether it is the live (most recent) session. */
export interface SessionHistoryEntry {
  session_id: number;
  is_current: boolean;
  /** The lesson was closed, so even the live session isn't running. */
  closed: boolean;
  tier: VerdictTier;
  summary: SessionSummary;
  errors: number;
  warnings: number;
  infos: number;
}

/** Short termination-state label for a session row. The live session that hasn't
 * terminated is still "running"; a past one that didn't is "incomplete" (its
 * non-termination is already a finding in the verdict — this is just a glance). */
export function terminationLabel(entry: SessionHistoryEntry): string {
  const s = entry.summary;
  if (s.abnormal) return "abnormal";
  if (s.terminated) return "terminated";
  if (s.initialized) return entry.is_current && !entry.closed ? "running" : "incomplete";
  return "not started";
}

/** One-line per-run finding summary, e.g. "2 errors · 1 warning" or "no findings". */
export function findingSummary(entry: SessionHistoryEntry): string {
  const parts: string[] = [];
  if (entry.errors) parts.push(`${entry.errors} error${entry.errors === 1 ? "" : "s"}`);
  if (entry.warnings) parts.push(`${entry.warnings} warning${entry.warnings === 1 ? "" : "s"}`);
  if (entry.infos) parts.push(`${entry.infos} info`);
  return parts.length ? parts.join(" · ") : "no findings";
}

/** The export-scope choices the UI offers (FR-REP-03 "any subset"). */
export type ExportScope = "current" | "all" | "selected";

/** The FR-REP-03 selection sent to the report commands. Mirrors Rust `ScopeRequest`:
 * `sessions` omitted ⇒ the current attempt (the default). */
export interface ScopeRequest {
  include_event_logs: boolean;
  sessions?: "all" | { ids: number[] };
}

/** Build the scope a report export sends: the current attempt (default), all
 * sessions, or the chosen subset (ascending ids, for a deterministic request). An
 * empty "selected" set falls back to current, so an export is never silently
 * static-only. Pure, so the scope→request mapping is unit-tested. */
export function exportScopeRequest(
  scope: ExportScope,
  selectedSessions: Set<number>,
  includeEventLogs: boolean,
): ScopeRequest {
  const base: ScopeRequest = { include_event_logs: includeEventLogs };
  if (scope === "all") return { ...base, sessions: "all" };
  if (scope === "selected" && selectedSessions.size > 0) {
    return { ...base, sessions: { ids: [...selectedSessions].sort((a, b) => a - b) } };
  }
  return base; // current attempt (the default scope)
}
