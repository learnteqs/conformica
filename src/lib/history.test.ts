import { describe, expect, it } from "vitest";
import {
  exportScopeRequest,
  findingSummary,
  terminationLabel,
  type SessionHistoryEntry,
} from "./history";

function entry(over: Partial<SessionHistoryEntry>): SessionHistoryEntry {
  return {
    session_id: 1,
    is_current: false,
    closed: false,
    tier: "conformant",
    summary: {
      call_count: 0,
      first_seq: 0,
      last_seq: 0,
      initialized: false,
      terminated: false,
      abnormal: false,
    },
    errors: 0,
    warnings: 0,
    infos: 0,
    ...over,
  };
}

describe("terminationLabel", () => {
  it("reports the termination state, distinguishing a live un-terminated run", () => {
    expect(terminationLabel(entry({ summary: { ...entry({}).summary, abnormal: true } }))).toBe(
      "abnormal",
    );
    expect(
      terminationLabel(entry({ summary: { ...entry({}).summary, initialized: true, terminated: true } })),
    ).toBe("terminated");
    // Initialized-but-not-terminated reads differently for the live vs a past session.
    const open = { ...entry({}).summary, initialized: true };
    expect(terminationLabel(entry({ is_current: true, summary: open }))).toBe("running");
    expect(terminationLabel(entry({ is_current: false, summary: open }))).toBe("incomplete");
    expect(terminationLabel(entry({ is_current: true, closed: true, summary: open }))).toBe("incomplete");
    expect(terminationLabel(entry({}))).toBe("not started");
  });
});

describe("findingSummary", () => {
  it("pluralizes and joins the per-run counts, or says no findings", () => {
    expect(findingSummary(entry({}))).toBe("no findings");
    expect(findingSummary(entry({ errors: 1 }))).toBe("1 error");
    expect(findingSummary(entry({ errors: 2, warnings: 1, infos: 3 }))).toBe(
      "2 errors · 1 warning · 3 info",
    );
  });
});

describe("exportScopeRequest", () => {
  it("omits sessions for the current scope (the Rust default)", () => {
    expect(exportScopeRequest("current", new Set([1, 2]), false)).toEqual({
      include_event_logs: false,
    });
  });

  it("sends the all-sessions scope", () => {
    expect(exportScopeRequest("all", new Set(), true)).toEqual({
      include_event_logs: true,
      sessions: "all",
    });
  });

  it("sends the selected ids ascending (deterministic request)", () => {
    expect(exportScopeRequest("selected", new Set([3, 1, 2]), false)).toEqual({
      include_event_logs: false,
      sessions: { ids: [1, 2, 3] },
    });
  });

  it("falls back to current when selected is empty (never silently static-only)", () => {
    expect(exportScopeRequest("selected", new Set(), true)).toEqual({
      include_event_logs: true,
    });
  });
});
