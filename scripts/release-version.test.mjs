// Tests for scripts/release-version.mjs. Run by `npm run verify:release`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { guard, plan, runMarker, STAMPS } from "./release-version.mjs";

const manual = (over) => ({
  event: "workflow_dispatch",
  version: "0.1.0",
  stage: "alpha",
  prerelease: "true",
  tags: [],
  releases: [],
  runId: "100",
  ...over,
});
const rel = (tag_name, draft = false, body = "") => ({ tag_name, draft, body });

test("first build of a version and stage is .1", () => {
  assert.deepEqual(plan(manual({})), { build: true, tag: "v0.1.0-alpha.1", version: "0.1.0-alpha.1", msiVersion: "0.1.0", prerelease: true });
});

test("next number follows the highest tag or release, drafts included", () => {
  const p = plan(manual({ tags: ["v0.1.0-alpha.1", "v0.1.0-alpha.2"], releases: [rel("v0.1.0-alpha.2"), rel("v0.1.0-alpha.3", true)] }));
  assert.equal(p.tag, "v0.1.0-alpha.4");
});

test("a tag with no release counts as used", () => {
  assert.equal(plan(manual({ tags: ["v0.1.0-alpha.7"] })).tag, "v0.1.0-alpha.8");
});

test("numbers are counted per version and per stage, numerically", () => {
  const used = ["v0.1.0-alpha.9", "v0.1.0-alpha.10", "v0.1.0-beta.2", "v0.2.0-alpha.5", "v0.1.0-alpha.3-fix", "v0.1.0-alpha.03", "v0.1.0-dryrun.1"];
  assert.equal(plan(manual({ tags: used })).tag, "v0.1.0-alpha.11");
  assert.equal(plan(manual({ tags: used, stage: "beta" })).tag, "v0.1.0-beta.3");
  assert.equal(plan(manual({ tags: used, version: "0.2.0" })).tag, "v0.2.0-alpha.6");
  assert.equal(plan(manual({ tags: used, version: "0.10.0" })).tag, "v0.10.0-alpha.1");
});

test("stage release is the plain version and is never rebuilt", () => {
  const p = plan(manual({ stage: "release", prerelease: "false", tags: ["v0.1.0-beta.4"] }));
  assert.deepEqual(p, { build: true, tag: "v0.1.0", version: "0.1.0", msiVersion: "0.1.0", prerelease: false });
  assert.throws(() => plan(manual({ stage: "release", tags: ["v0.1.0"] })), /already has a tag or a release/);
  assert.throws(() => plan(manual({ stage: "release", releases: [rel("v0.1.0", true)] })), /already has a tag or a release/);
});

test("a re-run keeps the number its first attempt drafted", () => {
  const releases = [rel("v0.1.0-alpha.3", true, `notes\n${runMarker("100")}`), rel("v0.1.0-alpha.2")];
  assert.equal(plan(manual({ releases, tags: ["v0.1.0-alpha.2"] })).tag, "v0.1.0-alpha.3");
  // Another run does not take that draft; it moves past it.
  assert.equal(plan(manual({ releases, tags: ["v0.1.0-alpha.2"], runId: "101" })).tag, "v0.1.0-alpha.4");
  // The marker must match the whole run id.
  assert.equal(plan(manual({ releases: [rel("v0.1.0-alpha.3", true, runMarker("1000"))], runId: "100" })).tag, "v0.1.0-alpha.4");
});

test("a re-run whose release was already published stops", () => {
  assert.throws(() => plan(manual({ releases: [rel("v0.1.0-alpha.3", false, runMarker("100"))] })), /already published/);
});

test("bad inputs stop the run", () => {
  for (const version of ["", "0.1", "v0.1.0", "0.1.0-alpha.1", "01.0.0", " 0.1.0"]) {
    assert.throws(() => plan(manual({ version })), /three numbers/, version);
  }
  assert.throws(() => plan(manual({ stage: "rc" })), /Stage/);
  assert.throws(() => plan(manual({ prerelease: "" })), /prerelease/);
  // Alpha and beta are pre-releases even with the box unticked (the form's default).
  assert.equal(plan(manual({ stage: "beta", prerelease: "false" })).prerelease, true);
  assert.equal(plan(manual({ stage: "alpha", prerelease: "false" })).prerelease, true);
  assert.equal(plan(manual({ stage: "release", prerelease: "true" })).prerelease, true);
});

test("a tag push builds only when no release has that tag", () => {
  const push = (pushedTag, releases = []) => plan({ event: "push", pushedTag, tags: [pushedTag], releases, runId: "1" });
  assert.deepEqual(push("v0.0.0-signtest.1"), { build: true, tag: "v0.0.0-signtest.1", version: "0.0.0-signtest.1", msiVersion: "0.0.0", prerelease: true });
  assert.equal(push("v0.1.0").prerelease, false);
  assert.equal(push("v0.1.0-alpha.2", [rel("v0.1.0-alpha.2")]).build, false);
  assert.equal(push("v0.1.0-alpha.2", [rel("v0.1.0-alpha.2", true)]).build, false);
  assert.throws(() => push("release-1"), /not vX\.Y\.Z/);
  // "Re-run all jobs" of a tag-push run builds again into its own draft, and only that.
  assert.equal(push("v0.1.0-alpha.2", [rel("v0.1.0-alpha.2", true, runMarker("1"))]).build, true);
  assert.equal(push("v0.1.0-alpha.2", [rel("v0.1.0-alpha.2", false, runMarker("1"))]).build, false);
});

test("stamping the real version files changes only the version fields", () => {
  for (const [path, stamp] of Object.entries(STAMPS)) {
    const before = readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
    const after = stamp(before, "0.3.0-beta.7", "0.3.0");
    const changed = before.split("\n").filter((line, i) => line !== after.split("\n")[i]);
    assert.equal(after.split("\n").length, before.split("\n").length, path);
    assert.ok(changed.length >= 1 && changed.length <= 2, `${path}: ${changed.length} lines changed`);
    if (path.endsWith(".json")) JSON.parse(after);
  }
  const conf = JSON.parse(STAMPS["src-tauri/tauri.conf.json"](readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"), "0.3.0-beta.7", "0.3.0"));
  assert.equal(conf.version, "0.3.0-beta.7");
  assert.equal(conf.bundle.windows.wix.version, "0.3.0");
  const lock = JSON.parse(STAMPS["package-lock.json"](readFileSync(new URL("../package-lock.json", import.meta.url), "utf8"), "0.3.0-beta.7"));
  assert.equal(lock.version, "0.3.0-beta.7");
  assert.equal(lock.packages[""].version, "0.3.0-beta.7");
});

test("stamping stops when a version field is missing", () => {
  assert.throws(() => STAMPS["src-tauri/Cargo.lock"]('name = "other"\nversion = "1.0.0"\n', "0.3.0"), /Expected one/);
});

test("release.yml writes the run marker that plan looks for", () => {
  const wf = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.ok(wf.includes(runMarker("${{ github.run_id }}")), "release body must carry the run marker");
  assert.ok(wf.includes("node scripts/release-version.mjs plan"));
  assert.ok(wf.includes('node scripts/release-version.mjs stamp "$VERSION" "$CORE_VERSION"'));
  assert.ok(wf.includes("node scripts/release-version.mjs guard"));
});

test("stamping works on a CRLF checkout (Windows runners)", () => {
  for (const [path, stamp] of Object.entries(STAMPS)) {
    // Normalise first: on a Windows runner the checkout may already be CRLF.
    const lf = readFileSync(new URL(`../${path}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
    const after = stamp(lf.replace(/\n/g, "\r\n"), "0.3.0-beta.7", "0.3.0");
    assert.equal(after, stamp(lf, "0.3.0-beta.7", "0.3.0").replace(/\n/g, "\r\n"), path);
  }
});

test("guard lets a job upload only to no release or this run's own draft", () => {
  const g = (releases) => () => guard({ tag: "v0.1.0-alpha.3", releases, runId: "100" });
  g([])();
  g([rel("v0.1.0-alpha.2"), rel("v0.1.0-alpha.4", true)])();
  g([rel("v0.1.0-alpha.3", true, runMarker("100"))])();
  assert.throws(g([rel("v0.1.0-alpha.3", false, runMarker("100"))]), /already published/);
  assert.throws(g([rel("v0.1.0-alpha.3", false)]), /already published/);
  assert.throws(g([rel("v0.1.0-alpha.3", true, runMarker("101"))]), /another run/);
  assert.throws(g([rel("v0.1.0-alpha.3", true)]), /another run/);
});
