// Tests for scripts/winget-manifests.mjs. Run by .github/workflows/winget.yml.
import { test } from "node:test";
import assert from "node:assert/strict";
import { fill, values } from "./winget-manifests.mjs";

const sha = "ab".repeat(32);
const release = (over = {}) => ({
  tag_name: "v1.2.3",
  draft: false,
  published_at: "2027-01-02T03:04:05Z",
  assets: [
    { name: "Conformica_1.2.3_x64_en-US.msi", browser_download_url: "https://example.test/msi" },
    { name: "Conformica_1.2.3_x64-setup.exe", browser_download_url: "https://example.test/exe", digest: `sha256:${sha}` },
  ],
  ...over,
});

test("takes the setup .exe, its checksum and the publication date", () => {
  assert.deepEqual(values("1.2.3", release(), sha), {
    VERSION: "1.2.3",
    DATE: "2027-01-02",
    URL: "https://example.test/exe",
    SHA256: sha.toUpperCase(),
  });
});

test("refuses a draft, a missing installer and a checksum that differs", () => {
  assert.throws(() => values("1.2.3", release({ draft: true }), sha), /not published/);
  assert.throws(() => values("1.2.3", release({ assets: [] }), sha), /has no Conformica_1\.2\.3_x64-setup\.exe/);
  assert.throws(() => values("1.2.3", release(), "cd".repeat(32)), /Checksum mismatch/);
});

test("fills every placeholder and refuses an unknown one", () => {
  assert.equal(fill("a: {{VERSION}} b: v{{VERSION}}", { VERSION: "1.2.3" }), "a: 1.2.3 b: v1.2.3");
  assert.throws(() => fill("{{NOPE}}", {}), /Unknown placeholder/);
});
