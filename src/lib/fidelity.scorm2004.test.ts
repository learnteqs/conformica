import { beforeEach, describe, expect, it } from "vitest";
import { Scorm2004API } from "scorm-again";

// SCORM 2004 LMS-fidelity self-test (FR-S20-03). Asserts the embedded LMS
// (scorm-again) honours the 2004 CMI model — defaults, read/write permissions,
// types/vocabularies, the score.scaled −1..1 range, ISO-8601 durations, and the
// 401/404/405/406/407 error matrix. The 2004 half of the anti-lying keystone.

interface Api {
  Initialize(p: string): string;
  GetValue(e: string): string;
  SetValue(e: string, v: string): string;
  GetLastError(): string;
}

function lms(): Api {
  const api = new Scorm2004API({ autocommit: false }) as unknown as Api;
  api.Initialize("");
  return api;
}

describe("SCORM 2004 LMS fidelity", () => {
  let api: Api;
  beforeEach(() => {
    api = lms();
  });

  it("initializes the mandatory cmi defaults", () => {
    expect(api.GetValue("cmi.completion_status")).toBe("unknown");
    expect(api.GetValue("cmi.success_status")).toBe("unknown");
    expect(api.GetValue("cmi.score.scaled")).toBe("");
    expect(api.GetValue("cmi.mode")).toBe("normal");
    expect(api.GetLastError()).toBe("0");
  });

  it("rejects writes to read-only elements with error 404", () => {
    for (const el of ["cmi.learner_id", "cmi.credit"]) {
      expect(api.SetValue(el, "x")).toBe("false");
      expect(api.GetLastError()).toBe("404");
    }
  });

  it("rejects reads of write-only elements with error 405", () => {
    for (const el of ["cmi.exit", "cmi.session_time"]) {
      expect(api.GetValue(el)).toBe("");
      expect(api.GetLastError()).toBe("405");
    }
  });

  it("rejects type mismatches with error 406 (bad number, vocabulary, ISO-8601 duration)", () => {
    expect(api.SetValue("cmi.score.scaled", "abc")).toBe("false");
    expect(api.GetLastError()).toBe("406");
    expect(api.SetValue("cmi.completion_status", "bogus")).toBe("false");
    expect(api.GetLastError()).toBe("406");
    expect(api.SetValue("cmi.session_time", "10")).toBe("false");
    expect(api.GetLastError()).toBe("406");
  });

  it("rejects out-of-range values with error 407 (score.scaled must be −1..1)", () => {
    expect(api.SetValue("cmi.score.scaled", "2")).toBe("false");
    expect(api.GetLastError()).toBe("407");
  });

  it("accepts valid writes and reads them back", () => {
    expect(api.SetValue("cmi.score.scaled", "0.5")).toBe("true");
    expect(api.SetValue("cmi.completion_status", "completed")).toBe("true");
    expect(api.SetValue("cmi.session_time", "PT1H30M")).toBe("true");
    expect(api.GetValue("cmi.score.scaled")).toBe("0.5");
    expect(api.GetValue("cmi.completion_status")).toBe("completed");
    expect(api.GetLastError()).toBe("0");
  });

  it("supports at least the suspend_data SPM of 64000 characters", () => {
    expect(api.SetValue("cmi.suspend_data", "a".repeat(64000))).toBe("true");
    expect(api.GetValue("cmi.suspend_data").length).toBe(64000);
    expect(api.GetLastError()).toBe("0");
  });

  it("reports an undefined data-model element with error 401", () => {
    expect(api.GetValue("cmi.bogus")).toBe("");
    expect(api.GetLastError()).toBe("401");
  });
});
