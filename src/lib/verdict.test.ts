import { describe, expect, it } from "vitest";
import { verdictLabel, type VerdictTier } from "./verdict";

describe("verdictLabel", () => {
  it("labels every tier", () => {
    const cases: [VerdictTier, string][] = [
      ["conformant", "Conformant"],
      ["conformant-with-warnings", "Conformant with warnings"],
      ["not-tested", "Not tested"],
      ["non-conformant", "Non-conformant"],
    ];
    for (const [tier, label] of cases) {
      expect(verdictLabel(tier)).toBe(label);
    }
  });
});
