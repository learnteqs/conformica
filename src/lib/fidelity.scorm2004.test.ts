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
  GetErrorString(c: string): string;
  GetDiagnostic(c: string): string;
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

  it("reports a general set failure (351) for an invalid (empty) element", () => {
    expect(api.SetValue("", "x")).toBe("false");
    expect(api.GetLastError()).toBe("351");
  });

  it("returns the standard error string for each code (incl. 351/391 diagnostics)", () => {
    const strings: [string, string][] = [
      ["0", "No Error"],
      ["101", "General Exception"],
      ["102", "General Initialization Failure"],
      ["112", "Termination Before Initialization"],
      ["122", "Retrieve Data Before Initialization"],
      ["201", "General Argument Error"],
      ["301", "General Get Failure"],
      ["351", "General Set Failure"],
      ["391", "General Commit Failure"], // a fallback code; not reached in normal use
      ["401", "Undefined Data Model Element"],
      ["404", "Data Model Element Is Read Only"],
      ["405", "Data Model Element Is Write Only"],
      ["406", "Data Model Element Type Mismatch"],
      ["407", "Data Model Element Value Out Of Range"],
    ];
    for (const [code, text] of strings) {
      expect(api.GetErrorString(code)).toBe(text);
    }
  });

  it("provides a human-readable diagnostic for an error code", () => {
    expect(api.GetDiagnostic("406")).toContain("data format");
  });

  it("round-trips interactions and objectives and enforces the interaction type vocab", () => {
    expect(api.SetValue("cmi.interactions.0.id", "q1")).toBe("true");
    expect(api.GetValue("cmi.interactions.0.id")).toBe("q1");
    expect(api.SetValue("cmi.interactions.0.type", "choice")).toBe("true");
    expect(api.GetValue("cmi.interactions.0.type")).toBe("choice");
    expect(api.SetValue("cmi.interactions.0.type", "bogus")).toBe("false");
    expect(api.GetLastError()).toBe("406");
    expect(api.SetValue("cmi.objectives.0.id", "obj1")).toBe("true");
    expect(api.GetValue("cmi.objectives.0.id")).toBe("obj1");
    expect(api.SetValue("cmi.objectives.0.score.scaled", "0.5")).toBe("true");
    expect(api.GetValue("cmi.objectives.0.score.scaled")).toBe("0.5");
  });
});
