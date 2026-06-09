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
