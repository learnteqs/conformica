import { describe, expect, it } from "vitest";
import type { SessionEvent } from "./session";
import {
  cmiMatches,
  EMPTY_FILTERS,
  eventMatches,
  eventSeverity,
  filterEvents,
  findingMatches,
  sessionIds,
} from "./search";

function call(over: Partial<SessionEvent>): SessionEvent {
  return {
    seq: 0,
    session_id: 1,
    transport: "scorm",
    kind: "scorm-call",
    timestamp_ms: 0,
    function: "LMSSetValue",
    args: ["cmi.core.lesson_status", "completed"],
    return_value: "true",
    error_code: "0",
    ...over,
  };
}

describe("eventSeverity", () => {
  it("treats a non-zero error code and a force-kill as error", () => {
    expect(eventSeverity(call({ error_code: "0" }))).toBe("ok");
    expect(eventSeverity(call({ error_code: undefined }))).toBe("ok");
    expect(eventSeverity(call({ error_code: "405" }))).toBe("error");
    expect(eventSeverity(call({ kind: "force-kill", function: "(force-kill)" }))).toBe("error");
    expect(eventSeverity(call({ kind: "reset", function: "(reset)" }))).toBe("ok");
  });
});

describe("eventMatches", () => {
  const e = call({ seq: 7, args: ["cmi.objectives.0.id", "obj1"], error_code: "405" });
  it("matches function, args, error code, and exact seq; case-insensitive", () => {
    expect(eventMatches(e, "")).toBe(true);
    expect(eventMatches(e, "setvalue")).toBe(true);
    expect(eventMatches(e, "objectives")).toBe(true);
    expect(eventMatches(e, "405")).toBe(true);
    expect(eventMatches(e, "7")).toBe(true); // exact seq
    expect(eventMatches(e, "nope")).toBe(false);
  });
});

describe("filterEvents", () => {
  const events = [
    call({ seq: 0, session_id: 1, function: "LMSInitialize", args: [""] }),
    call({ seq: 1, session_id: 1, error_code: "405", args: ["cmi.core.lesson_status", "bad"] }),
    call({ seq: 2, session_id: 2, kind: "force-kill", function: "(force-kill)", args: [] }),
  ];
  it("composes severity, kind, session, and text", () => {
    expect(filterEvents(events, EMPTY_FILTERS)).toHaveLength(3);
    expect(filterEvents(events, { ...EMPTY_FILTERS, severity: "error" })).toHaveLength(2);
    expect(filterEvents(events, { ...EMPTY_FILTERS, session: 2 })).toHaveLength(1);
    expect(filterEvents(events, { ...EMPTY_FILTERS, kind: "force-kill" })).toHaveLength(1);
    // Composing: errors in session 1 only.
    expect(
      filterEvents(events, { ...EMPTY_FILTERS, severity: "error", session: 1 }),
    ).toHaveLength(1);
  });
});

describe("global search across panels (FR-UI-07)", () => {
  it("a CMI element name hits both the data-model node and the calls that touched it", () => {
    const term = "lesson_status";
    const events = [
      call({ seq: 0, function: "LMSSetValue", args: ["cmi.core.lesson_status", "completed"] }),
      call({ seq: 1, function: "LMSSetValue", args: ["cmi.core.score.raw", "85"] }),
    ];
    const cmi = {
      element: "cmi.core.lesson_status",
      value: "completed",
      permission: "rw",
      writes: [],
    };
    expect(filterEvents(events, { ...EMPTY_FILTERS, search: term })).toHaveLength(1);
    expect(cmiMatches(cmi, term)).toBe(true);
    expect(cmiMatches({ ...cmi, element: "cmi.core.score.raw" }, term)).toBe(false);
  });

  it("findings match by rule id or message", () => {
    const f = { rule_id: "RT-STATUS-VOCAB", severity: "error" as const, message: "bad status value" };
    expect(findingMatches(f, "status")).toBe(true);
    expect(findingMatches(f, "rt-status")).toBe(true);
    expect(findingMatches(f, "objective")).toBe(false);
  });
});

describe("sessionIds", () => {
  it("returns distinct ids sorted", () => {
    expect(sessionIds([call({ session_id: 2 }), call({ session_id: 1 }), call({ session_id: 2 })])).toEqual([1, 2]);
  });
});

// NFR-04: the log data-layer (filter / search / session list) stays correct and
// bounded over a 10k-event session ("10k-event sessions navigable").
describe("scales to a 10k-event session", () => {
  // 10k events across 2 sessions; even seqs are clean, odd seqs carry an error.
  const events: SessionEvent[] = Array.from({ length: 10_000 }, (_, i) =>
    call({ seq: i, session_id: (i % 2) + 1, error_code: i % 2 === 0 ? "0" : "405" }),
  );

  it("filters, searches, and lists sessions correctly at scale", () => {
    expect(filterEvents(events, EMPTY_FILTERS)).toHaveLength(10_000);
    expect(sessionIds(events)).toEqual([1, 2]);
    expect(filterEvents(events, { ...EMPTY_FILTERS, severity: "error" })).toHaveLength(5_000);
    expect(filterEvents(events, { ...EMPTY_FILTERS, session: 1 })).toHaveLength(5_000);
    expect(filterEvents(events, { ...EMPTY_FILTERS, search: "lesson_status" })).toHaveLength(10_000);
  });
});
