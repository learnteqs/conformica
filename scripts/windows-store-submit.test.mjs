// Tests for scripts/windows-store-submit.mjs, against a stand-in for Microsoft's API.
// Run by `npm run verify:release`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { credentials, description, isHigher, releaseNotes, submit } from "./windows-store-submit.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const UPLOAD = "https://upload.test/zip?sig=a+b";

/** Microsoft's side: remembers the calls and answers from `over` or with the usual reply. */
function store(over = {}) {
  const calls = [];
  const published = {
    id: "2",
    pricing: { priceId: "Free" },
    targetPublishMode: "Manual",
    listings: { "en-us": { baseListing: { title: "Conformica", description: "old", releaseNotes: "old", keywords: ["SCORM"] } } },
    applicationPackages: [{ id: "p", fileName: "Conformica_1.0.2_x64.msix", fileStatus: "Uploaded", version: "1.0.2.0" }],
    fileUploadUrl: UPLOAD,
  };
  const replies = {
    "POST token": { access_token: "t" },
    "GET ": { primaryName: "Conformica", lastPublishedApplicationSubmission: { id: "1" } },
    "GET /submissions/1": published,
    "POST /submissions": published,
    "PUT /submissions/2": {},
    "PUT upload": "",
    "POST /submissions/2/commit": { status: "CommitStarted" },
    "GET /submissions/2/status": { status: "PreProcessing", statusDetails: { errors: [], warnings: [] } },
    "DELETE /submissions/2": "",
    ...over,
  };
  const fetch = async (url, { method, body, headers }) => {
    const { host, pathname } = new URL(url);
    const where = { "login.microsoftonline.com": "token", "upload.test": "upload" }[host];
    const key = `${method} ${where ?? pathname.replace("/v1.0/my/applications/STORE", "")}`;
    calls.push({ key, url, body, headers });
    let reply = replies[key];
    if (Array.isArray(reply)) reply = reply.length > 1 ? reply.shift() : reply[0];
    if (typeof reply === "number") return new Response("no", { status: reply });
    return new Response(typeof reply === "string" ? reply : JSON.stringify(reply));
  };
  return { fetch, calls, keys: () => calls.map((c) => c.key) };
}

const send = (fake, over = {}) => {
  const lines = [];
  return submit({
    account: { tenantId: "tenant", clientId: "client", clientSecret: "secret" },
    storeId: "STORE",
    version: "1.0.3",
    fileName: "Conformica_1.0.3_x64.msix",
    zip: Buffer.from("zip"),
    notes: "new notes",
    text: "new description",
    fetch: fake.fetch,
    log: (l) => lines.push(l),
    wait: async () => {},
    ...over,
  }).then((result) => ({ result, log: lines.join("\n") }));
};

test("sends the package, the notes and the description, and leaves the rest alone", async () => {
  const fake = store({ "GET /submissions/2/status": [{ status: "CommitStarted" }, 503, { status: "PreProcessing" }] });
  const { result, log } = await send(fake);
  assert.match(result, /1\.0\.3 is with Microsoft/);

  const put = JSON.parse(fake.calls.find((c) => c.key === "PUT /submissions/2").body);
  assert.deepEqual(put.listings["en-us"].baseListing, {
    title: "Conformica",
    description: "new description",
    releaseNotes: "new notes",
    keywords: ["SCORM"],
  });
  assert.deepEqual(put.pricing, { priceId: "Free" });
  assert.equal(put.targetPublishMode, "Immediate");
  assert.deepEqual(
    put.applicationPackages.map((p) => [p.fileName, p.fileStatus]),
    [["Conformica_1.0.2_x64.msix", "PendingDelete"], ["Conformica_1.0.3_x64.msix", "PendingUpload"]],
  );

  const upload = fake.calls.find((c) => c.key === "PUT upload");
  assert.equal(upload.url, "https://upload.test/zip?sig=a%2Bb");
  assert.equal(upload.headers["x-ms-blob-type"], "BlockBlob");
  assert.equal(upload.headers.Authorization, undefined);
  assert.doesNotMatch(log, /sig=|secret/);
  assert.ok(!fake.keys().includes("DELETE /submissions/2"));
});

test("a check only reads", async () => {
  const fake = store();
  const { result } = await send(fake, { checkOnly: true });
  assert.match(result, /Nothing was sent.*The way is free/);
  assert.deepEqual(fake.keys(), ["POST token", "GET ", "GET /submissions/1"]);
});

test("sends nothing when the Store has this version or a newer one", async () => {
  for (const version of ["1.0.2", "1.0.1"]) {
    const fake = store();
    assert.match((await send(fake, { version })).result, /already has 1\.0\.2\.0/);
    assert.ok(!fake.keys().includes("POST /submissions"));
  }
});

test("never touches an update that someone else has open", async () => {
  const app = { primaryName: "Conformica", lastPublishedApplicationSubmission: { id: "1" }, pendingApplicationSubmission: { id: "9" } };
  const fake = store({ "GET ": app });
  await assert.rejects(send(fake), /already holds an update/);
  assert.deepEqual(fake.keys(), ["POST token", "GET ", "GET /submissions/1"]);
  assert.match((await send(store({ "GET ": app }), { checkOnly: true })).result, /already holds an update/);
});

test("takes its own submission back when a step fails or Microsoft refuses it", async () => {
  const refused = { status: "CommitFailed", statusDetails: { errors: [{ code: "InvalidArchive", details: "bad zip" }] } };
  for (const [over, reason] of [
    [{ "PUT /submissions/2": 400 }, /PUT .* answered 400/],
    [{ "PUT upload": 403 }, /Uploading the package failed \(403\)\.$/],
    [{ "POST /submissions/2/commit": 409 }, /answered 409/],
    [{ "GET /submissions/2/status": refused }, /CommitFailed.*InvalidArchive: bad zip/],
  ]) {
    const fake = store(over);
    await assert.rejects(send(fake), reason);
    assert.equal(fake.keys().at(-1), "DELETE /submissions/2");
  }
});

test("a submission that Microsoft is still checking is left in place", async () => {
  const fake = store({ "GET /submissions/2/status": { status: "CommitStarted" } });
  assert.match((await send(fake)).result, /still checking/);
  assert.ok(!fake.keys().includes("DELETE /submissions/2"));
});

test("says why Microsoft refused the sign-in", async () => {
  const fetch = async () => new Response(JSON.stringify({ error_description: "key expired" }), { status: 401 });
  await assert.rejects(send({ fetch }), /refused the sign-in \(401\): key expired/);
});

test("no secrets means not set up yet; some of them is a mistake", () => {
  assert.equal(credentials({ MICROSOFT_STORE_TENANT_ID: "" }), null);
  assert.throws(() => credentials({ MICROSOFT_STORE_TENANT_ID: "a" }), /missing: MICROSOFT_STORE_CLIENT_ID, MICROSOFT_STORE_CLIENT_SECRET/);
  assert.deepEqual(
    credentials({ MICROSOFT_STORE_TENANT_ID: "a", MICROSOFT_STORE_CLIENT_ID: "b", MICROSOFT_STORE_CLIENT_SECRET: "c\n" }),
    { tenantId: "a", clientId: "b", clientSecret: "c" },
  );
});

test("compares versions by number", () => {
  assert.ok(isHigher("1.0.10", "1.0.9.0"));
  assert.ok(isHigher("2.0.0", "1.9.9.0"));
  assert.ok(!isHigher("1.0.3", "1.0.3.0"));
  assert.ok(!isHigher("1.0.3", "1.1.0.0"));
});

test("the changelog gives \"What's new\" for every version from 1.0.1 on", () => {
  const changelog = read("CHANGELOG.md");
  const versions = [...changelog.matchAll(/^## \[(\d+\.\d+\.\d+)\]/gm)].map((m) => m[1]).filter((v) => v !== "1.0.0");
  assert.ok(versions.includes("1.0.3"));
  for (const v of versions) assert.doesNotMatch(releaseNotes(changelog, v), /\*\*|`|\]\(/);
  assert.match(releaseNotes(changelog, "1.0.3"), /^Courses that read their own files .*\n\nAll changes: https:\S+\/v1\.0\.3$/);
  assert.throws(() => releaseNotes(changelog, "9.9.9"), /no section for 9\.9\.9/);
  assert.throws(() => releaseNotes("\n## [1.0.4] — x\n\n### Fixed\n\n- a", "1.0.4"), /no opening paragraph/);
});

test("the description keeps its paragraphs", () => {
  const text = description(read("packaging/windows-store/listing.md"));
  assert.match(text, /^Conformica is a local-first/);
  assert.match(text, /\n\nWHAT IT DOES\n- Opens/);
  assert.match(text, /not an official SCORM certification\.$/);
  assert.doesNotMatch(text, /^>/m);
});

test("the reason for runFullTrust fits the form's 500 characters", () => {
  const reason = read("packaging/windows-store/listing.md").match(/needs `runFullTrust`\*\*[^\n]*\r?\n\r?\n> ([^\n\r]+)/)[1];
  assert.ok(reason.length <= 500, `${reason.length} characters`);
});
