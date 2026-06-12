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
  const learner = { id: "L1", name: "Ada Lovelace" };
  const query = (url: string) => new URLSearchParams(url.split("?")[1]);

  it("builds the wrapper URL with a root-relative sco, version, learner, entry, token", () => {
    const url = hostUrl("content://localhost", { identifier: "item-1", url: "index.html" }, "12", learner, "ab-initio", "1");
    expect(url.startsWith("content://localhost/__conformica__/host.html?")).toBe(true);
    const q = query(url);
    expect(q.get("sco")).toBe("/index.html");
    expect(q.get("version")).toBe("12");
    expect(q.get("learnerId")).toBe("L1");
    expect(q.get("learnerName")).toBe("Ada Lovelace");
    expect(q.get("entry")).toBe("ab-initio");
    expect(q.get("token")).toBe("1");
    expect(q.get("launchData")).toBeNull();
  });

  it("includes manifest launch_data and mastery_score when present, and a resume entry", () => {
    const url = hostUrl(
      "http://content.localhost",
      { identifier: "item-a", url: "/sub/a.html?p=1", data_from_lms: "seed", mastery_score: "0.8" },
      "2004",
      learner,
      "resume",
      "7",
    );
    const q = query(url);
    expect(q.get("sco")).toBe("/sub/a.html?p=1");
    expect(q.get("entry")).toBe("resume");
    expect(q.get("token")).toBe("7");
    expect(q.get("launchData")).toBe("seed");
    expect(q.get("masteryScore")).toBe("0.8");
  });

  it("passes the 2004 measure-init thresholds when present (FR-S20-05)", () => {
    const url = hostUrl(
      "content://localhost",
      {
        identifier: "item-a",
        url: "a.html",
        completion_threshold: "0.8",
        scaled_passing_score: "0.6",
      },
      "2004",
      learner,
      "ab-initio",
      "1",
    );
    const q = query(url);
    expect(q.get("completionThreshold")).toBe("0.8");
    expect(q.get("scaledPassingScore")).toBe("0.6");
  });

  it("omits the measure-init thresholds for SCORM 1.2 (the elements don't exist there)", () => {
    const url = hostUrl(
      "content://localhost",
      {
        identifier: "item-a",
        url: "a.html",
        completion_threshold: "0.8",
        scaled_passing_score: "0.6",
      },
      "12",
      learner,
      "ab-initio",
      "1",
    );
    const q = query(url);
    expect(q.get("completionThreshold")).toBeNull();
    expect(q.get("scaledPassingScore")).toBeNull();
    // And they're absent when the manifest didn't supply them, even for 2004.
    const none = hostUrl("content://localhost", { identifier: "a", url: "a.html" }, "2004", learner, "ab-initio", "1");
    expect(query(none).get("completionThreshold")).toBeNull();
  });

  it("URL-encodes a hostile learner identity so it can't inject params or a fragment (LCH-05)", () => {
    // The learner id/name are now user-editable (FR-LCH-05); adversarial characters
    // must be percent-encoded, not break out into other params or a fragment.
    const hostile = { id: "x&version=2004&token=evil#frag", name: '&=?/ a"q\'' };
    const url = hostUrl("content://localhost", { identifier: "item-1", url: "index.html" }, "12", hostile, "ab-initio", "9");
    const q = query(url);
    // The injection attempt does not override the real params…
    expect(q.get("version")).toBe("12");
    expect(q.get("token")).toBe("9");
    // …it round-trips exactly as the value of learnerId/learnerName…
    expect(q.get("learnerId")).toBe("x&version=2004&token=evil#frag");
    expect(q.get("learnerName")).toBe('&=?/ a"q\'');
    // …and the raw URL has no unencoded injection or fragment.
    expect(url).not.toContain("&version=2004");
    expect(url.includes("#")).toBe(false);
  });

  it("passes flow nav validity for 2004 (request_valid seeding, FR-S20-06)", () => {
    const nav = { continue: true, previous: false, choice: ["a", "b"] };
    const url = hostUrl(
      "content://localhost",
      { identifier: "a", url: "a.html" },
      "2004",
      learner,
      "ab-initio",
      "1",
      nav,
    );
    const q = query(url);
    expect(q.get("navContinue")).toBe("true");
    expect(q.get("navPrevious")).toBe("false");
    expect(q.get("navChoice")).toBe(JSON.stringify(["a", "b"]));
  });

  it("omits nav validity for SCORM 1.2 (no adl.nav) and when not provided", () => {
    const nav = { continue: true, previous: true, choice: ["a"] };
    const url12 = hostUrl(
      "content://localhost",
      { identifier: "a", url: "a.html" },
      "12",
      learner,
      "ab-initio",
      "1",
      nav,
    );
    expect(query(url12).get("navContinue")).toBeNull();
    const none = hostUrl("content://localhost", { identifier: "a", url: "a.html" }, "2004", learner, "ab-initio", "1");
    expect(query(none).get("navContinue")).toBeNull();
  });
});
