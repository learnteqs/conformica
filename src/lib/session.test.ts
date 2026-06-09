import { describe, expect, it } from "vitest";
import { mergeEventsBySeq, type SessionEvent } from "./session";

function ev(seq: number): SessionEvent {
  return {
    seq,
    session_id: 1,
    transport: "scorm",
    kind: "scorm-call",
    timestamp_ms: seq,
    function: "LMSSetValue",
    args: [],
  };
}

describe("mergeEventsBySeq", () => {
  it("dedupes overlapping seqs and keeps order (reload + stream race)", () => {
    const snapshot = [ev(0), ev(1), ev(2)];
    const streamed = [ev(2), ev(3)]; // seq 2 overlaps the snapshot
    expect(mergeEventsBySeq(snapshot, streamed).map((e) => e.seq)).toEqual([0, 1, 2, 3]);
  });

  it("orders out-of-order arrivals by seq", () => {
    expect(mergeEventsBySeq([ev(3)], [ev(1), ev(2)]).map((e) => e.seq)).toEqual([1, 2, 3]);
  });
});
