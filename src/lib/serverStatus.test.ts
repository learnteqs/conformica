import { describe, expect, it } from "vitest";
import { formatServerStatus } from "./serverStatus";

describe("formatServerStatus", () => {
  it("shows the loopback address once the port is known", () => {
    expect(formatServerStatus("ok", 50515)).toBe(
      "embedded server: ok (127.0.0.1:50515)",
    );
  });

  it("omits the address while still checking", () => {
    expect(formatServerStatus("checking", null)).toBe(
      "embedded server: checking",
    );
  });
});
