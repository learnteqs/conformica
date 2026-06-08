import { describe, expect, it } from "vitest";
import { contentUrl, hostUrl } from "./launch";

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

describe("hostUrl", () => {
  it("builds the wrapper URL with a root-relative sco and version", () => {
    expect(hostUrl("content://localhost", "index.html", "12")).toBe(
      "content://localhost/__conformica__/host.html?sco=%2Findex.html&version=12",
    );
  });

  it("encodes launch params and normalizes the leading slash", () => {
    expect(hostUrl("http://content.localhost", "/sub/a.html?p=1", "2004")).toBe(
      "http://content.localhost/__conformica__/host.html?sco=%2Fsub%2Fa.html%3Fp%3D1&version=2004",
    );
  });
});
