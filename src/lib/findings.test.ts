import { describe, expect, it } from "vitest";
import { describeFindings, summarizeFindings, type Finding } from "./findings";

const finding = (severity: Finding["severity"]): Finding => ({
  rule_id: "X",
  severity,
  message: "m",
});

describe("findings summary", () => {
  it("counts by severity", () => {
    expect(
      summarizeFindings([finding("error"), finding("error"), finding("warning")]),
    ).toEqual({ error: 2, warning: 1, info: 0 });
  });

  it("describes counts with pluralization", () => {
    expect(describeFindings([finding("error"), finding("warning")])).toBe(
      "1 error, 1 warning",
    );
    expect(describeFindings([finding("error"), finding("error")])).toBe("2 errors");
    expect(describeFindings([])).toBe("no findings");
  });
});
