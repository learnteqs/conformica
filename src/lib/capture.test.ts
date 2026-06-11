import { describe, expect, it } from "vitest";
import { Scorm12API } from "scorm-again";
import { capture12, type CapturedCall } from "./capture";

type ApiObject = Record<string, (...args: unknown[]) => unknown>;

function harness() {
  const api = new Scorm12API({ autocommit: false });
  const calls: CapturedCall[] = [];
  let clock = 0;
  capture12(api as unknown as ApiObject, () => (clock += 1), (call) => calls.push(call));
  return { api, calls };
}

describe("capture12 (against real scorm-again)", () => {
  it("captures a valid Initialize→Finish session with returns and error codes", () => {
    const { api, calls } = harness();
    api.LMSInitialize("");
    api.LMSSetValue("cmi.core.lesson_status", "completed");
    const status = api.LMSGetValue("cmi.core.lesson_status");
    api.LMSFinish("");

    expect(status).toBe("completed");
    expect(calls.map((c) => c.function)).toEqual([
      "LMSInitialize",
      "LMSSetValue",
      "LMSGetValue",
      "LMSFinish",
    ]);
    // A clean call reports error code "0".
    expect(calls[0].error_code).toBe("0");
    expect(calls[2].return_value).toBe("completed");
    // Timestamps come from the injected clock, in order.
    expect(calls.map((c) => c.timestamp_ms)).toEqual([1, 2, 3, 4]);
  });

  it("truncates an oversized captured value at the source (APP-04 storm bound)", () => {
    const { api, calls } = harness();
    api.LMSInitialize("");
    const huge = "x".repeat(300 * 1024); // 300 KiB, over MAX_CAPTURED_VALUE_CHARS
    api.LMSSetValue("cmi.suspend_data", huge);
    const captured = calls.find((c) => c.function === "LMSSetValue")!.args[1];
    expect(captured.length).toBeLessThan(huge.length);
    expect(captured).toContain("truncated by Conformica");
    // Still over the 2004 SPM, so the length rule isn't masked (Prime Directive 1).
    expect(captured.length).toBeGreaterThan(64_000);
  });

  it("does not note-truncate a multibyte value whose code points fit the cap", () => {
    const { api, calls } = harness();
    api.LMSInitialize("");
    // 50000 astral chars = 100000 UTF-16 units (> the 70000-unit fast path) but
    // only 50000 code POINTS (< the cap) — nothing is dropped, so no note.
    const v = "😀".repeat(50_000);
    api.LMSSetValue("cmi.suspend_data", v);
    const captured = calls.find((c) => c.function === "LMSSetValue")!.args[1];
    expect(captured).toBe(v);
    expect(captured).not.toContain("truncated");
  });

  it("captures an invalid-state call (LMSGetValue before LMSInitialize)", () => {
    const { api, calls } = harness();
    const value = api.LMSGetValue("cmi.core.lesson_status");

    // SCORM 1.2: a get before initialize returns "" and flags a non-zero error.
    expect(value).toBe("");
    expect(calls).toHaveLength(1);
    expect(calls[0].function).toBe("LMSGetValue");
    expect(calls[0].error_code).not.toBe("0");
  });
});
