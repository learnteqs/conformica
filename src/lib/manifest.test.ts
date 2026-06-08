import { describe, expect, it } from "vitest";
import type { Finding } from "./findings";
import { findingsForNode, nodeStatus, sequencingSummary } from "./manifest";

const findings: Finding[] = [
  { rule_id: "A", severity: "info", message: "i", node: "x" },
  { rule_id: "B", severity: "error", message: "e", node: "x" },
  { rule_id: "C", severity: "warning", message: "w", node: "y" },
  { rule_id: "D", severity: "error", message: "no node" },
];

describe("nodeStatus", () => {
  it("returns the worst severity anchored to a node", () => {
    expect(nodeStatus(findings, "x")).toBe("error");
    expect(nodeStatus(findings, "y")).toBe("warning");
  });

  it("is null for a node with no findings", () => {
    expect(nodeStatus(findings, "z")).toBeNull();
  });
});

describe("findingsForNode", () => {
  it("returns only findings anchored to the node", () => {
    expect(findingsForNode(findings, "x").map((f) => f.rule_id)).toEqual(["A", "B"]);
    expect(findingsForNode(findings, "z")).toEqual([]);
  });
});

describe("sequencingSummary", () => {
  it("summarizes control mode, objectives, and rule presence", () => {
    expect(
      sequencingSummary({
        control_mode: { choice: true, flow: true },
        objective_ids: ["a", "b"],
        has_limit_conditions: true,
        has_rollup_rules: false,
        has_sequencing_rules: false,
      }),
    ).toBe("choice, flow · 2 objective(s) · limit conditions");
  });

  it("falls back to 'present' for an empty sequencing block", () => {
    expect(
      sequencingSummary({
        has_limit_conditions: false,
        has_rollup_rules: false,
        has_sequencing_rules: false,
      }),
    ).toBe("present");
  });
});
