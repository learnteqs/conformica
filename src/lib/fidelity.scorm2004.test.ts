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

  it("refuses Initialize / Terminate with an argument, which opens or ends nothing", () => {
    // RT-NEVER-TERMINATED reads the "false".
    const fresh = new Scorm2004API({ autocommit: false }) as unknown as Api & {
      Terminate(p: string): string;
    };
    expect(fresh.Initialize("x")).toBe("false");
    expect(fresh.Initialize("")).toBe("true");
    expect(fresh.Terminate("x")).toBe("false");
    expect(fresh.SetValue("cmi.completion_status", "completed")).toBe("true");
    expect(fresh.Terminate("")).toBe("true");
    expect(fresh.GetLastError()).toBe("0");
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

  it("rejects an out-of-vocabulary exit value with error 406", () => {
    // Backs RT-EXIT-CONSISTENCY's siblings: cmi.exit vocab is enforced.
    for (const v of ["suspend", "normal", "logout", "time-out", ""])
      expect(api.SetValue("cmi.exit", v)).toBe("true");
    expect(api.SetValue("cmi.exit", "bogus")).toBe("false");
    expect(api.GetLastError()).toBe("406");
  });

  it("enforces interaction learner_response vs type and result vocabulary", () => {
    // Backs RT-INTERACTION-RESPONSE — the three ways content can send a bad value.
    api.SetValue("cmi.interactions.0.id", "q1");
    api.SetValue("cmi.interactions.0.type", "true-false");
    expect(api.SetValue("cmi.interactions.0.learner_response", "true")).toBe("true");
    expect(api.SetValue("cmi.interactions.0.learner_response", "bogus")).toBe("false");
    expect(api.GetLastError()).toBe("406"); // type/format mismatch
    expect(api.SetValue("cmi.interactions.0.result", "bogusresult")).toBe("false");
    expect(api.GetLastError()).toBe("406"); // result vocabulary
    // learner_response before type is set → dependency not established (408).
    api.SetValue("cmi.interactions.1.id", "q2");
    expect(api.SetValue("cmi.interactions.1.learner_response", "x")).toBe("false");
    expect(api.GetLastError()).toBe("408");
  });

  it("captures adl.nav.request (write-only) and rejects a bad request with 406", () => {
    // Backs RT-NAV-REQUEST and S20-06 capture: nav requests are write-only; the LMS
    // accepts legal requests and refuses out-of-vocabulary ones.
    expect(api.GetValue("adl.nav.request")).toBe(""); // write-only
    expect(api.GetLastError()).toBe("405");
    for (const v of ["continue", "previous", "exit", "exitAll"])
      expect(api.SetValue("adl.nav.request", v)).toBe("true");
    expect(api.SetValue("adl.nav.request", "bogus")).toBe("false");
    expect(api.GetLastError()).toBe("406");
  });

  it("accepts the timestamp / language / blank values SCORM 2004 allows", () => {
    // Over-strict rejection here would surface as a false content Error.
    expect(api.SetValue("cmi.location", "")).toBe("true");
    expect(api.SetValue("cmi.learner_preference.language", "en-GB-oxendict")).toBe("true");
    expect(api.SetValue("cmi.interactions.0.id", "q0")).toBe("true");
    expect(api.SetValue("cmi.interactions.0.timestamp", "2026-10-19T12:00:00Z")).toBe("true");
    expect(api.GetLastError()).toBe("0");
  });

  it("exposes credit/mode as read-only with normal defaults", () => {
    // Backs RT-CREDIT-MODE: mode/credit are LMS-set; Phase 1 launches normal+credit.
    expect(api.GetValue("cmi.mode")).toBe("normal");
    expect(api.GetValue("cmi.credit")).toBe("credit");
    expect(api.SetValue("cmi.mode", "browse")).toBe("false");
    expect(api.GetLastError()).toBe("404");
  });
});

// FR-S20-05 measure-init: the LMS seeds cmi.completion_threshold and
// cmi.scaled_passing_score from the manifest BEFORE the SCO initializes (they are
// read-only to content). host.html does exactly this — `api.cmi.<el> = value` on the
// 2004 API, pre-Initialize. This proves the mechanism against the real embedded LMS:
// the SCO can READ the seeds, cannot forge them, and an out-of-range value THROWS —
// which is precisely why host.html wraps the seeding in try/catch (Prime Directive 2).
describe("SCORM 2004 measure-init seeding (FR-S20-05)", () => {
  interface SeedableApi extends Api {
    cmi: { completion_threshold: string; scaled_passing_score: string };
  }

  function seeded(completionThreshold?: string, scaledPassingScore?: string): SeedableApi {
    const api = new Scorm2004API({ autocommit: false }) as unknown as SeedableApi;
    // Seed directly on cmi, pre-Initialize — exactly the host.html path.
    if (completionThreshold != null) api.cmi.completion_threshold = completionThreshold;
    if (scaledPassingScore != null) api.cmi.scaled_passing_score = scaledPassingScore;
    api.Initialize("");
    return api;
  }

  it("makes the seeded thresholds readable by content after Initialize", () => {
    const api = seeded("0.8", "0.6");
    expect(api.GetValue("cmi.completion_threshold")).toBe("0.8");
    expect(api.GetValue("cmi.scaled_passing_score")).toBe("0.6");
    expect(api.GetLastError()).toBe("0");
  });

  it("leaves the thresholds empty when the manifest seeded nothing", () => {
    const api = seeded();
    expect(api.GetValue("cmi.completion_threshold")).toBe("");
    expect(api.GetValue("cmi.scaled_passing_score")).toBe("");
  });

  it("forbids content from writing the thresholds (read-only, error 404)", () => {
    const api = seeded("0.8", "0.6");
    expect(api.SetValue("cmi.completion_threshold", "0.1")).toBe("false");
    expect(api.GetLastError()).toBe("404");
    expect(api.SetValue("cmi.scaled_passing_score", "0.1")).toBe("false");
    expect(api.GetLastError()).toBe("404");
    // The rejected writes leave the seeded values intact.
    expect(api.GetValue("cmi.completion_threshold")).toBe("0.8");
    expect(api.GetValue("cmi.scaled_passing_score")).toBe("0.6");
  });

  it("throws on an out-of-range seed (the reason host.html wraps seeding in try/catch)", () => {
    const api = new Scorm2004API({ autocommit: false }) as unknown as SeedableApi;
    // completion_threshold is 0..1, scaled_passing_score is −1..1 — a value outside
    // the range throws on direct assignment even before Initialize.
    expect(() => {
      api.cmi.completion_threshold = "1.5";
    }).toThrow();
    expect(() => {
      api.cmi.scaled_passing_score = "2";
    }).toThrow();
  });

  it("rejects a non-canonical decimal form — which is why Rust canonicalizes before seeding", () => {
    // scorm-again's setter regex is stricter than an xs:decimal: it rejects a leading
    // dot, a leading '+', a bare trailing dot, and over-precision. A conformant manifest
    // may write ".5"/"+0.6"/"1." — seeding those raw would THROW and (under host.html's
    // catch) silently drop a value FR-S20-05 mandates. Rust canonicalizes them first, so
    // the value the host actually receives is accepted and seeded.
    const api = new Scorm2004API({ autocommit: false }) as unknown as SeedableApi;
    expect(() => {
      api.cmi.completion_threshold = ".5";
    }).toThrow();
    expect(() => {
      api.cmi.scaled_passing_score = "+0.6";
    }).toThrow();
    // The canonical forms Rust emits instead are accepted and read back by content.
    const ok = seeded("0.5", "0.6");
    expect(ok.GetValue("cmi.completion_threshold")).toBe("0.5");
    expect(ok.GetValue("cmi.scaled_passing_score")).toBe("0.6");
  });
});

// Mirror of host.html's filter: only ids a `{target=ID}choice` request can express.
function choiceTargets(ids: string[]): string[] {
  return ids.map(String).filter((id) => /^[^{}\s]+$/.test(id));
}

// FR-S20-06/07: host.html seeds adl.nav.request_valid from Rust's flow-only
// `nav_validity` BEFORE the SCO initializes. This mirrors that seeding exactly
// (keep the two in lockstep) and pins what content then reads, so a scorm-again
// change to the request_valid read path fails here, not only in the on-device walk.
describe("SCORM 2004 request_valid seeding (host.html path)", () => {
  interface NavSeedableApi extends Api {
    adl: {
      nav: {
        request_valid: {
          continue: string;
          previous: string;
          choice: { setAll(values: Record<string, string>): void };
        };
      };
    };
  }

  // Mirror of host.html's request_valid seed.
  function seedNav(api: NavSeedableApi, cont: string, prev: string, choiceIds: string[]) {
    const rv = api.adl.nav.request_valid;
    rv.continue = cont;
    rv.previous = prev;
    const map: Record<string, string> = {};
    for (const id of choiceTargets(choiceIds)) map["{target=" + id + "}"] = "true";
    rv.choice.setAll(map);
  }

  function launched(cont: string, prev: string, choiceIds: string[]): NavSeedableApi {
    const api = new Scorm2004API({ autocommit: false }) as unknown as NavSeedableApi;
    seedNav(api, cont, prev, choiceIds);
    api.Initialize("");
    return api;
  }

  it("reads back the seeded continue / previous", () => {
    const api = launched("true", "false", ["sco-1", "sco-2", "sco-3"]);
    expect(api.GetValue("adl.nav.request_valid.continue")).toBe("true");
    expect(api.GetValue("adl.nav.request_valid.previous")).toBe("false");
  });

  it("answers choice true for every listed (valid) target", () => {
    const api = launched("true", "false", ["sco-1", "sco-2", "sco-3"]);
    for (const id of ["sco-1", "sco-2", "sco-3"]) {
      expect(api.GetValue(`adl.nav.request_valid.choice.{target=${id}}`)).toBe("true");
      expect(api.GetLastError()).toBe("0");
    }
  });

  it("answers false for an unlisted choice target and for any jump — what resolve_nav does", () => {
    // flow.rs: a choice resolves only to a listed (determinate, launchable) id, and
    // `jump` is never valid in the flow-only model, so "false" is the truthful answer.
    const api = launched("true", "false", ["sco-1", "sco-2"]);
    expect(api.GetValue("adl.nav.request_valid.choice.{target=nope}")).toBe("false");
    expect(api.GetValue("adl.nav.request_valid.jump.{target=sco-2}")).toBe("false");
  });
});

describe("SCORM 2004 request_valid seeding — inexpressible targets", () => {
  it("never answers true for a target scorm-again would refuse as a choice request", () => {
    // An identifier with whitespace or braces (not a valid xs:ID) can't form a
    // `{target=ID}choice` request scorm-again accepts (NAVEvent regex `[^{}\s]+`), so
    // claiming it valid would make content's trusting write fail with 406.
    const api = new Scorm2004API({ autocommit: false }) as unknown as Api & {
      adl: { nav: { request_valid: { choice: { setAll(v: Record<string, string>): void } } } };
    };
    const map: Record<string, string> = {};
    for (const id of choiceTargets(["ok", "a b", "x{y}"])) map["{target=" + id + "}"] = "true";
    api.adl.nav.request_valid.choice.setAll(map);
    api.Initialize("");
    expect(api.GetValue("adl.nav.request_valid.choice.{target=ok}")).toBe("true");
    expect(api.GetValue("adl.nav.request_valid.choice.{target=a b}")).not.toBe("true");
    expect(api.GetValue("adl.nav.request_valid.choice.{target=x{y}}")).not.toBe("true");
  });
});
