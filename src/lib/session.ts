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
