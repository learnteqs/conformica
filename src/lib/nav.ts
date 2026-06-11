// Multi-SCO flow navigation (FR-S20-07) on the UI side: when content terminates a
// session with a pending adl.nav.request, the inspector resolves the next unit
// (Rust's flow model — resolve_nav) and auto-advances; and it seeds the truthful
// adl.nav.request_valid.* (FR-S20-06). The resolution + validity are Rust's; these
// are the pure helpers that decide WHEN to advance, unit-tested independently.

import type { SessionEvent } from "./session";
import type { LaunchTarget } from "./launch";

/** Mirrors the Rust `FlowItem` returned by `resolve_nav` — the unit to launch next. */
export interface FlowItem {
  identifier: string;
  title?: string;
  target: LaunchTarget;
}

/** Mirrors the Rust `NavValidity` from `nav_validity` — what the wrapper seeds into
 * `adl.nav.request_valid.*` so the content's reads answer truthfully (FR-S20-06). */
export interface NavValidity {
  continue: boolean;
  previous: boolean;
  choice: string[];
}

function isSet(fn: string): boolean {
  return fn === "SetValue" || fn === "LMSSetValue";
}

/** Whether the content cleanly terminated the session (called Terminate/LMSFinish).
 * A force-kill or reset marker is not a clean termination and never auto-advances. */
export function sessionTerminated(events: SessionEvent[]): boolean {
  return events.some(
    (e) => e.kind === "scorm-call" && (e.function === "Terminate" || e.function === "LMSFinish"),
  );
}

/** The final ACCEPTED `adl.nav.request` the content wrote in a session (write-only,
 * last write wins), if it is a launch-advancing request — `continue`, `previous`, or
 * a SCORM-2004 `{target=ID}choice`; otherwise null. Drives the FR-S20-07
 * auto-advance. A rejected write (non-zero error) never took effect, so it's ignored;
 * `exit`/`abandon`/`jump`/etc. don't advance. The authority on whether the request
 * resolves to a launch is Rust's `resolve_nav`; this just filters what's worth asking. */
export function pendingNavRequest(events: SessionEvent[]): string | null {
  let request: string | null = null;
  for (const e of events) {
    if (
      e.kind === "scorm-call" &&
      isSet(e.function) &&
      e.args[0] === "adl.nav.request" &&
      (e.error_code == null || e.error_code === "0")
    ) {
      request = e.args[1] ?? null;
    }
  }
  if (request == null) return null;
  const r = request.trim();
  const advancing = r === "continue" || r === "previous" || /^\{target=[^}]+\}choice$/.test(r);
  return advancing ? r : null;
}
