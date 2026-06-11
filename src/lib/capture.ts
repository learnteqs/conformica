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
 * Per-captured-value char cap (mirrors the Rust store's MAX_EVENT_VALUE_BYTES).
 * A single oversized value — e.g. a megabyte `suspend_data` — is truncated for
 * CAPTURE only (the SCO still receives the real value) so it can't bloat the IPC
 * batch or the Rust deserialize (APP-04 / Prime Directive 2). Kept well above the
 * 64000-char 2004 SPM, so length-based conformance checks still see an over-limit
 * value. The truncation is visible (a note), never silent.
 */
export const MAX_CAPTURED_VALUE_CHARS = 128 * 1024;

function cap(value: string): string {
  return value.length > MAX_CAPTURED_VALUE_CHARS
    ? value.slice(0, MAX_CAPTURED_VALUE_CHARS) +
        `…[truncated by Conformica: ${value.length} chars]`
    : value;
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
        args: args.map((arg) => cap(String(arg))),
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
