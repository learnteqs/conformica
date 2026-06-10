// Log filtering (FR-UI-02) and the global search across log / data model / findings
// (FR-UI-07). Pure functions so the matching is unit-tested independently of the UI.

import type { SessionEvent } from "./session";
import type { CmiElement } from "./cmi";
import type { Finding } from "./findings";

export type LogSeverity = "all" | "ok" | "error";

/** The composing log filters (FR-UI-02): a text term plus severity, kind, session. */
export interface LogFilters {
  search: string;
  severity: LogSeverity;
  kind: "all" | SessionEvent["kind"];
  session: number | "all";
}

export const EMPTY_FILTERS: LogFilters = {
  search: "",
  severity: "all",
  kind: "all",
  session: "all",
};

/** A failed call, or a force-kill marker, reads as "error"; everything else "ok". */
export function eventSeverity(e: SessionEvent): "ok" | "error" {
  if (e.kind === "force-kill") return "error";
  if (e.kind === "scorm-call" && e.error_code != null && e.error_code !== "0") {
    return "error";
  }
  return "ok";
}

/** Case-insensitive match of a term against an event's function/args/return/error,
 * or an exact seq match. Empty term matches everything. */
export function eventMatches(e: SessionEvent, term: string): boolean {
  if (!term) return true;
  const t = term.toLowerCase();
  return (
    e.function.toLowerCase().includes(t) ||
    e.args.some((a) => a.toLowerCase().includes(t)) ||
    (e.return_value?.toLowerCase().includes(t) ?? false) ||
    (e.error_code?.toLowerCase().includes(t) ?? false) ||
    String(e.seq) === term
  );
}

/** Apply all log filters (they compose with AND). */
export function filterEvents(events: SessionEvent[], f: LogFilters): SessionEvent[] {
  return events.filter(
    (e) =>
      (f.kind === "all" || e.kind === f.kind) &&
      (f.session === "all" || e.session_id === f.session) &&
      (f.severity === "all" || eventSeverity(e) === f.severity) &&
      eventMatches(e, f.search),
  );
}

/** A CMI element matches the search by its path or current value (FR-UI-07). */
export function cmiMatches(el: CmiElement, term: string): boolean {
  if (!term) return true;
  const t = term.toLowerCase();
  return el.element.toLowerCase().includes(t) || el.value.toLowerCase().includes(t);
}

/** A finding matches the search by rule id or message (FR-UI-07). */
export function findingMatches(f: Finding, term: string): boolean {
  if (!term) return true;
  const t = term.toLowerCase();
  return f.rule_id.toLowerCase().includes(t) || f.message.toLowerCase().includes(t);
}

/** Distinct session ids in event order, for the session filter dropdown. */
export function sessionIds(events: SessionEvent[]): number[] {
  return [...new Set(events.map((e) => e.session_id))].sort((a, b) => a - b);
}
