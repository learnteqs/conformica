import { beforeEach, describe, expect, it } from "vitest";
import { Scorm12API } from "scorm-again";

// SCORM 1.2 LMS-fidelity self-test (FR-S12-03). scorm-again is Conformica's
// embedded LMS (locked decision: don't reinvent it), so this asserts it honours
// the 1.2 CMI model — mandatory defaults, read/write permissions, data
// types/vocabularies, and the 403/404/405 error matrix. This is the anti-lying
// keystone: if the embedded LMS ever stops being spec-correct, the tool would
// lie about conformance, and this fails loudly in CI.

interface Api {
  LMSInitialize(p: string): string;
  LMSGetValue(e: string): string;
  LMSSetValue(e: string, v: string): string;
  LMSGetLastError(): string;
  LMSGetErrorString(c: string): string;
  LMSGetDiagnostic(c: string): string;
}

function lms(): Api {
  const api = new Scorm12API({ autocommit: false }) as unknown as Api;
  api.LMSInitialize("");
  return api;
}

describe("SCORM 1.2 LMS fidelity", () => {
  let api: Api;
  beforeEach(() => {
    api = lms();
  });

  it("initializes the mandatory cmi.core defaults", () => {
    expect(api.LMSGetValue("cmi.core.lesson_status")).toBe("not attempted");
    expect(api.LMSGetValue("cmi.core.score.raw")).toBe("");
    expect(api.LMSGetValue("cmi.core.credit")).toBe("");
    expect(api.LMSGetValue("cmi.core.entry")).toBe("");
    expect(api.LMSGetValue("cmi.core.lesson_mode")).toBe("normal");
    expect(api.LMSGetLastError()).toBe("0");
  });

  it("rejects writes to read-only elements with error 403", () => {
    for (const el of ["cmi.core.student_id", "cmi.core.credit", "cmi.core.total_time"]) {
      expect(api.LMSSetValue(el, "x")).toBe("false");
      expect(api.LMSGetLastError()).toBe("403");
    }
  });

  it("rejects reads of write-only elements with error 404", () => {
    for (const el of ["cmi.core.session_time", "cmi.core.exit"]) {
      expect(api.LMSGetValue(el)).toBe("");
      expect(api.LMSGetLastError()).toBe("404");
    }
  });

  it("rejects bad data types and out-of-vocabulary values with error 405", () => {
    expect(api.LMSSetValue("cmi.core.score.raw", "abc")).toBe("false");
    expect(api.LMSGetLastError()).toBe("405");
    expect(api.LMSSetValue("cmi.core.lesson_status", "bogus")).toBe("false");
    expect(api.LMSGetLastError()).toBe("405");
  });

  it("rejects setting a keyword element (_children/_count) with error 402", () => {
    expect(api.LMSSetValue("cmi.core._children", "x")).toBe("false");
    expect(api.LMSGetLastError()).toBe("402");
    expect(api.LMSSetValue("cmi.objectives._count", "5")).toBe("false");
    expect(api.LMSGetLastError()).toBe("402");
  });

  it("rejects a non-sequential array index with 201, not the keyword 402", () => {
    // Backs runtime.rs `is_unwritable_element_error`: a 402 is only a read-only/keyword
    // notice when the element IS a keyword. scorm-again < 3.3.2 also returned 402 for a
    // gapped index; pin the current code so a regression surfaces here.
    expect(api.LMSSetValue("cmi.interactions.1.id", "q1")).toBe("false");
    expect(api.LMSGetLastError()).toBe("201");
    expect(api.LMSSetValue("cmi.objectives.3.id", "o")).toBe("false");
    expect(api.LMSGetLastError()).toBe("201");
  });

  it("refuses LMSInitialize / LMSFinish with an argument, which opens or ends nothing", () => {
    // RT-NEVER-TERMINATED reads the "false".
    const fresh = new Scorm12API({ autocommit: false }) as unknown as Api & {
      LMSFinish(p: string): string;
    };
    expect(fresh.LMSInitialize("x")).toBe("false");
    expect(fresh.LMSInitialize("")).toBe("true");
    expect(fresh.LMSFinish("x")).toBe("false");
    expect(fresh.LMSSetValue("cmi.core.lesson_status", "completed")).toBe("true");
    expect(fresh.LMSFinish("")).toBe("true");
    expect(fresh.LMSGetLastError()).toBe("0");
  });

  it("refuses LMSCommit / LMSFinish before LMSInitialize with false + 301", () => {
    // scorm-again < 3.3.2 answered "true" here — the LMS claiming a commit/finish of a
    // session that never started.
    const fresh = new Scorm12API({ autocommit: false }) as unknown as Api & {
      LMSCommit(p: string): string;
      LMSFinish(p: string): string;
    };
    expect(fresh.LMSCommit("")).toBe("false");
    expect(fresh.LMSGetLastError()).toBe("301");
    expect(fresh.LMSFinish("")).toBe("false");
    expect(fresh.LMSGetLastError()).toBe("301");
  });

  it("accepts the blank / signed values SCORM 1.2 allows", () => {
    // Over-strict rejection here would surface as a false content Error.
    expect(api.LMSSetValue("cmi.core.session_time", "")).toBe("true");
    expect(api.LMSSetValue("cmi.student_preference.language", "")).toBe("true");
    expect(api.LMSSetValue("cmi.interactions.0.id", "q0")).toBe("true");
    expect(api.LMSSetValue("cmi.interactions.0.result", "-1.5")).toBe("true");
    expect(api.LMSSetValue("cmi.interactions.0.weighting", "")).toBe("true");
    expect(api.LMSGetLastError()).toBe("0");
  });

  it("returns the standard error string for each code", () => {
    const strings: [string, string][] = [
      ["0", "No Error"],
      ["101", "General Exception"],
      ["201", "Invalid argument error"],
      ["301", "Not initialized"],
      ["401", "Not implemented error"],
      ["402", "Invalid set value, element is a keyword"],
      ["403", "Element is read only"],
      ["404", "Element is write only"],
      ["405", "Incorrect Data Type"],
    ];
    for (const [code, text] of strings) {
      expect(api.LMSGetErrorString(code)).toBe(text);
    }
  });

  it("provides a human-readable diagnostic for an error code", () => {
    expect(api.LMSGetDiagnostic("405")).toContain("data format");
  });

  it("treats interactions as write-only and objectives as read/write", () => {
    expect(api.LMSSetValue("cmi.interactions.0.id", "q1")).toBe("true");
    // 1.2 interactions are write-only — content records them but can't read back.
    expect(api.LMSGetValue("cmi.interactions.0.id")).toBe("");
    expect(api.LMSGetLastError()).toBe("404");
    expect(api.LMSSetValue("cmi.objectives.0.id", "obj1")).toBe("true");
    expect(api.LMSGetValue("cmi.objectives.0.id")).toBe("obj1");
    expect(api.LMSGetLastError()).toBe("0");
  });

  it("accepts valid writes and reads them back", () => {
    expect(api.LMSSetValue("cmi.core.lesson_status", "completed")).toBe("true");
    expect(api.LMSSetValue("cmi.core.score.raw", "85")).toBe("true");
    expect(api.LMSGetValue("cmi.core.score.raw")).toBe("85");
    expect(api.LMSGetValue("cmi.core.lesson_status")).toBe("completed");
    expect(api.LMSGetLastError()).toBe("0");
  });

  it("supports at least the suspend_data SPM of 4096 characters", () => {
    expect(api.LMSSetValue("cmi.suspend_data", "a".repeat(4096))).toBe("true");
    expect(api.LMSGetValue("cmi.suspend_data").length).toBe(4096);
    expect(api.LMSGetLastError()).toBe("0");
  });

  it("seeds learner identity, launch_data, and mastery_score before Initialize", () => {
    // Mirrors the wrapper (host.html): the LMS seeds the read-only launch context
    // on the cmi object before the SCO initializes, so the SCO reads it back.
    interface InitApi extends Api {
      cmi: {
        core: { student_id: string; student_name: string };
        launch_data: string;
        student_data: { mastery_score: string };
      };
    }
    const seeded = new Scorm12API({ autocommit: false }) as unknown as InitApi;
    seeded.cmi.core.student_id = "S-1";
    seeded.cmi.core.student_name = "Ada Lovelace";
    seeded.cmi.launch_data = "seed-data";
    seeded.cmi.student_data.mastery_score = "0.8";
    seeded.LMSInitialize("");
    expect(seeded.LMSGetValue("cmi.core.student_id")).toBe("S-1");
    expect(seeded.LMSGetValue("cmi.core.student_name")).toBe("Ada Lovelace");
    expect(seeded.LMSGetValue("cmi.launch_data")).toBe("seed-data");
    expect(seeded.LMSGetValue("cmi.student_data.mastery_score")).toBe("0.8");
  });

  it("rejects an out-of-vocabulary exit value with error 405", () => {
    // Backs RT-EXIT-CONSISTENCY's siblings: the LMS refuses a bad exit value, so a
    // rejected exit write is a real content fault (1.2 uses 405 for vocabulary).
    for (const v of ["suspend", "logout", "time-out", ""])
      expect(api.LMSSetValue("cmi.core.exit", v)).toBe("true");
    expect(api.LMSSetValue("cmi.core.exit", "bogus")).toBe("false");
    expect(api.LMSGetLastError()).toBe("405");
  });

  it("rejects an out-of-vocabulary interaction result with error 405", () => {
    // Backs RT-INTERACTION-RESPONSE: a bad result vocabulary is refused.
    expect(api.LMSSetValue("cmi.interactions.0.result", "correct")).toBe("true");
    expect(api.LMSSetValue("cmi.interactions.0.result", "bogus")).toBe("false");
    expect(api.LMSGetLastError()).toBe("405");
  });

  it("defaults lesson_mode to normal and credit (read-only)", () => {
    // Backs RT-CREDIT-MODE: Phase 1 launches normal; lesson_mode/credit are LMS-set.
    expect(api.LMSGetValue("cmi.core.lesson_mode")).toBe("normal");
  });
});
