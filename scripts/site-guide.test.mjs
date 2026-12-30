// Tests for the user guide (site/guide.html): its links lead somewhere, and the buttons,
// labels and results it names are the ones the app shows. If a label changes in the app,
// change the guide and its pictures with it. Run by `npm run verify:release`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const exists = (path) => existsSync(new URL(`../${path}`, import.meta.url));
const guide = read("site/guide.html");

test("every label the guide names is in the app", () => {
  const app = ["src/App.tsx", "src/components/ConformancePanel.tsx", "src/lib/verdict.ts", "src-tauri/src/lib.rs"]
    .map(read)
    .join("\n");
  const labels = [...guide.matchAll(/<b class="ui">([^<]+)<\/b>/g)].map((m) => m[1].replace(/\s+/g, " "));
  assert.ok(labels.length > 0);
  // The app builds this one from the format.
  assert.ok(app.includes("Saved ${format.toUpperCase()} report"));
  for (const label of new Set(labels)) {
    if (label !== "Saved HTML report") assert.ok(app.includes(label), `"${label}" is not in the app`);
  }
});

test("the guide explains every result the app can show", () => {
  const results = [...read("src/lib/verdict.ts").matchAll(/return "([^"]+)"/g)].map((m) => m[1]);
  assert.equal(results.length, 5);
  for (const result of results) assert.ok(guide.includes(`<h3><b class="ui">${result}</b></h3>`), result);
});

test("the guide's links, pictures and sample courses exist", () => {
  const home = read("site/index.html");
  for (const [, target] of guide.matchAll(/(?:href|src|srcset)="([^"]+)"/g)) {
    if (target.startsWith("https://")) continue;
    const [path, id] = target.split("#");
    const sample = path.match(/^samples\/(.+)\.zip$/);
    if (sample) {
      // The pages workflow zips these.
      assert.ok(exists(`fixtures/samples/${sample[1]}/imsmanifest.xml`), target);
    } else if (path && path !== "./") {
      assert.ok(exists(`site/${path}`), target);
    }
    if (id) assert.ok((path ? home : guide).includes(`id="${id}"`), target);
  }
  assert.ok(home.includes('href="guide.html"'));
});
