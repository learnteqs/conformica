// SCORM API capture shim. Wraps the eight API methods directly (not scorm-again's
// `.on()`/log events) so invalid-state calls that fire inside the state guard —
// e.g. LMSGetValue before LMSInitialize — are still captured with their real
// return value and error code (see the 2026-06-07 decision in docs/decisions.md).

/** A captured SCORM API call — the shape the Rust `session::ScormCall` expects. */
export interface CapturedCall {
  function: string;
  args: string[];
  return_value: string | null;
  error_code: string;
  timestamp_ms: number;
}

type ApiObject = Record<string, (...args: unknown[]) => unknown>;

/**
 * Per-captured-value cap (mirrors the Rust store's MAX_EVENT_VALUE_CHARS = 70000).
 * A single oversized value — e.g. a megabyte `suspend_data` — is truncated for
 * CAPTURE only (the SCO still receives the real value) so it can't bloat the IPC
 * batch or the Rust deserialize (APP-04 / Prime Directive 2). Truncated by code
 * POINTS and kept above the 64000-char 2004 SPM, so a multibyte value never drops
 * below the SPM at the source and mask a violation (Prime Directive 1). Visible
 * (a note), never silent.
 */
export const MAX_CAPTURED_VALUE_CHARS = 70_000;

/** SCORM methods take ≤2 args; cap captured args so a hostile call can't carry
 * thousands of values (mirrors the Rust store's MAX_CALL_ARGS). */
export const MAX_CALL_ARGS = 16;

function cap(value: string): string {
  if (value.length <= MAX_CAPTURED_VALUE_CHARS) return value; // units ≤ cap ⇒ points ≤ cap
  // Truncate by code POINTS (matching the Rust char cap) without materializing a
  // huge array: the first 2×cap code units hold at least `cap` code points.
  const points = Array.from(value.slice(0, MAX_CAPTURED_VALUE_CHARS * 2));
  // Units exceeded the cap but the code-point count didn't (surrogate pairs) —
  // nothing is actually dropped, so don't truncate or add a misleading note.
  if (points.length <= MAX_CAPTURED_VALUE_CHARS) return value;
  return (
    points.slice(0, MAX_CAPTURED_VALUE_CHARS).join("") +
    `…[truncated by Conformica: ${value.length} code units]`
  );
}

const SCORM12_METHODS = [
  "LMSInitialize",
  "LMSFinish",
  "LMSGetValue",
  "LMSSetValue",
  "LMSCommit",
  "LMSGetLastError",
  "LMSGetErrorString",
  "LMSGetDiagnostic",
] as const;

const SCORM2004_METHODS = [
  "Initialize",
  "Terminate",
  "GetValue",
  "SetValue",
  "Commit",
  "GetLastError",
  "GetErrorString",
  "GetDiagnostic",
] as const;

/**
 * Replace each named method on `api` with a wrapper that calls the original,
 * captures `{function, args, returnValue, errorCode, timestamp}`, and emits it.
 * The error code is read via the *captured-original* GetLastError so the shim's
 * own read is never recorded as a SCO call. SCORM's GetLastError does not clear
 * the error, so reading it for annotation is side-effect-free.
 */
function captureApi(
  api: ApiObject,
  methods: readonly string[],
  getLastError: string,
  now: () => number,
  emit: (call: CapturedCall) => void,
): void {
  const originalGetLastError = api[getLastError].bind(api) as () => unknown;
  for (const name of methods) {
    const original = api[name].bind(api);
    api[name] = (...args: unknown[]) => {
      const returnValue = original(...args);
      emit({
        function: name,
        args: args.slice(0, MAX_CALL_ARGS).map((arg) => cap(String(arg))),
        return_value: returnValue == null ? null : cap(String(returnValue)),
        error_code: String(originalGetLastError()),
        timestamp_ms: now(),
      });
      return returnValue;
    };
  }
}

/** Capture a SCORM 1.2 API object (`window.API`). */
export function capture12(
  api: ApiObject,
  now: () => number,
  emit: (call: CapturedCall) => void,
): void {
  captureApi(api, SCORM12_METHODS, "LMSGetLastError", now, emit);
}

/** Capture a SCORM 2004 API object (`window.API_1484_11`). */
export function capture2004(
  api: ApiObject,
  now: () => number,
  emit: (call: CapturedCall) => void,
): void {
  captureApi(api, SCORM2004_METHODS, "GetLastError", now, emit);
}
