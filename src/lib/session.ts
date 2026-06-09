// Mirrors the Rust `session::SessionEvent` shape emitted on "session:events" and
// returned by get_session_events.

export interface SessionEvent {
  seq: number;
  session_id: number;
  transport: "scorm";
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
