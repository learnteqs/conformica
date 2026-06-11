import { describe, expect, it } from "vitest";
import { pendingNavRequest, sessionTerminated } from "./nav";
import type { SessionEvent } from "./session";

function ev(over: Partial<SessionEvent>): SessionEvent {
  return {
    seq: 0,
    session_id: 1,
    transport: "scorm",
    kind: "scorm-call",
    timestamp_ms: 0,
    function: "SetValue",
    args: [],
    ...over,
  };
}

function navWrite(value: string, error = "0"): SessionEvent {
  return ev({ function: "SetValue", args: ["adl.nav.request", value], error_code: error });
}

describe("sessionTerminated", () => {
  it("is true only when the content called Terminate/LMSFinish", () => {
    expect(sessionTerminated([ev({ function: "Initialize" })])).toBe(false);
    expect(sessionTerminated([ev({ function: "Initialize" }), ev({ function: "Terminate" })])).toBe(
      true,
    );
    expect(sessionTerminated([ev({ function: "LMSFinish" })])).toBe(true);
    // A force-kill marker is not a clean termination.
    expect(sessionTerminated([ev({ kind: "force-kill", function: "(force-kill)" })])).toBe(false);
  });
});

describe("pendingNavRequest", () => {
  it("returns the final accepted launch-advancing request", () => {
    expect(pendingNavRequest([navWrite("continue")])).toBe("continue");
    expect(pendingNavRequest([navWrite("previous")])).toBe("previous");
    expect(pendingNavRequest([navWrite("{target=sco-2}choice")])).toBe("{target=sco-2}choice");
  });

  it("takes the last write (write-only, last wins)", () => {
    expect(pendingNavRequest([navWrite("previous"), navWrite("continue")])).toBe("continue");
  });

  it("ignores rejected writes and non-advancing requests", () => {
    expect(pendingNavRequest([navWrite("continue", "406")])).toBeNull(); // rejected
    expect(pendingNavRequest([navWrite("exit")])).toBeNull();
    expect(pendingNavRequest([navWrite("{target=}choice")])).toBeNull(); // empty target
    expect(pendingNavRequest([navWrite("")])).toBeNull();
    expect(pendingNavRequest([])).toBeNull();
    // A non-nav SetValue doesn't count.
    expect(pendingNavRequest([ev({ args: ["cmi.completion_status", "completed"] })])).toBeNull();
  });

  it("tolerates surrounding whitespace", () => {
    expect(pendingNavRequest([navWrite("  continue ")])).toBe("continue");
  });
});
