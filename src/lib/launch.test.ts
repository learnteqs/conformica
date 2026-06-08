import { describe, expect, it } from "vitest";
import { contentUrl } from "./launch";

describe("contentUrl", () => {
  it("joins a relative launch path onto the content origin", () => {
    expect(contentUrl("content://localhost", "index.html")).toBe(
      "content://localhost/index.html",
    );
  });

  it("strips a leading slash so the join isn't doubled", () => {
    expect(contentUrl("http://content.localhost", "/sub/a.html")).toBe(
      "http://content.localhost/sub/a.html",
    );
  });

  it("preserves manifest launch parameters", () => {
    expect(contentUrl("content://localhost", "start.html?p=1")).toBe(
      "content://localhost/start.html?p=1",
    );
  });
});
