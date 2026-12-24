// Mirrors the Rust `session::SessionEvent` shape emitted on "session:events" and
// returned by get_session_events.

/** A captured API call, or a lifecycle marker: session-start (a launch with its
 * learner identity, FR-UI-06 audit), reset, force-kill, closed (the inspector
 * closed the lesson), or capture-truncated
 * (recorded when a call storm or oversized values exceed the capture budget, APP-04). */
export type EventKind =
  | "scorm-call"
  | "session-start"
  | "reset"
  | "force-kill"
  | "closed"
  | "capture-truncated";

export interface SessionEvent {
  seq: number;
  session_id: number;
  transport: "scorm";
  kind: EventKind;
  timestamp_ms: number;
  function: string;
  args: string[];
  return_value?: string;
  error_code?: string;
}

/**
 * Merge event batches by `seq`, deduped and ordered — so the live stream and a
 * post-reload `get_session_events` snapshot can interleave without dropping or
 * double-rendering entries (seq is the store-wide monotonic key).
 */
export function mergeEventsBySeq(
  existing: SessionEvent[],
  incoming: SessionEvent[],
): SessionEvent[] {
  const bySeq = new Map<number, SessionEvent>();
  for (const event of existing) bySeq.set(event.seq, event);
  for (const event of incoming) bySeq.set(event.seq, event);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq);
}
