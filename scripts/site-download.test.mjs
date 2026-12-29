// Tests for site/download.js (which download the site suggests) and for the download
// links in site/index.html. Run by `npm run verify:release`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const sandbox = {};
vm.runInNewContext(readFileSync(new URL("../site/download.js", import.meta.url), "utf8"), sandbox);
const { detectOS } = sandbox.conformicaDownload;

const UA = {
  winChrome: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  winFirefox: "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
  macSafari: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15",
  macChrome: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  linuxFirefox: "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
  linuxChrome: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  iphone: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1",
  ipadOld: "Mozilla/5.0 (iPad; CPU OS 15_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/15.0 Mobile/15E148 Safari/604.1",
  android: "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
  chromeos: "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
};

test("desktop systems get their own download", () => {
  assert.equal(detectOS({ userAgent: UA.winChrome, platform: "Win32" }), "windows");
  assert.equal(detectOS({ userAgent: UA.winFirefox, platform: "Win32" }), "windows");
  assert.equal(detectOS({ userAgent: UA.macSafari, platform: "MacIntel", maxTouchPoints: 0 }), "mac");
  assert.equal(detectOS({ userAgent: UA.macChrome, platform: "MacIntel", userAgentData: { platform: "macOS" } }), "mac");
  assert.equal(detectOS({ userAgent: UA.linuxFirefox, platform: "Linux x86_64" }), "linux");
  assert.equal(detectOS({ userAgent: UA.linuxChrome, platform: "Linux x86_64", userAgentData: { platform: "Linux" } }), "linux");
  assert.equal(detectOS({ userAgent: UA.winChrome, platform: "Win32", userAgentData: { platform: "Windows" } }), "windows");
});

test("phones and tablets get no download, an iPad that calls itself a Mac included", () => {
  assert.equal(detectOS({ userAgent: UA.iphone, platform: "iPhone", maxTouchPoints: 5 }), "mobile");
  assert.equal(detectOS({ userAgent: UA.ipadOld, platform: "iPad", maxTouchPoints: 5 }), "mobile");
  assert.equal(detectOS({ userAgent: UA.macSafari, platform: "MacIntel", maxTouchPoints: 5 }), "mobile");
  assert.equal(detectOS({ userAgent: UA.android, platform: "Linux armv81", maxTouchPoints: 5 }), "mobile");
  assert.equal(detectOS({ userAgent: UA.android, userAgentData: { platform: "Android" } }), "mobile");
});

test("anything else suggests nothing", () => {
  assert.equal(detectOS({ userAgent: UA.chromeos, platform: "Linux x86_64", userAgentData: { platform: "Chrome OS" } }), "unknown");
  assert.equal(detectOS({ userAgent: "", platform: "" }), "unknown");
  assert.equal(detectOS(undefined), "unknown");
});

test("the download links name the Store and one release's files", () => {
  const html = readFileSync(new URL("../site/index.html", import.meta.url), "utf8");
  const base = "https://github.com/learnteqs/conformica/releases/download/";
  const links = {};
  for (const m of html.matchAll(/data-os="(\w+)">[\s\S]*?class="btn btn--primary download__btn" href="([^"]+)"/g)) links[m[1]] = m[2];
  assert.deepEqual(Object.keys(links).sort(), ["linux", "mac", "windows"]);
  // Windows installs from the Microsoft Store first; the setup file is the second button.
  assert.equal(links.windows, "https://apps.microsoft.com/detail/9P6WH9TV1JSK");
  const setup = html.match(/class="btn btn--ghost download__alt" href="([^"]+)"/)[1];
  const tag = links.mac.slice(base.length).split("/")[0];
  const v = tag.slice(1);
  assert.match(tag, /^v\d+\.\d+\.\d+$/);
  // Asset names as tauri-action uploads them (see any published release).
  assert.equal(setup, `${base}${tag}/Conformica_${v}_x64-setup.exe`);
  assert.equal(links.mac, `${base}${tag}/Conformica_${v}_universal.dmg`);
  assert.equal(links.linux, `${base}${tag}/Conformica_${v}_amd64.AppImage`);
  assert.ok(html.includes('<script src="download.js" defer></script>'));
  assert.ok(html.includes('id="hero-download" href="#download"'));
});

test("the uninstall steps cover every way to install and name no version", () => {
  const html = readFileSync(new URL("../site/index.html", import.meta.url), "utf8");
  const section = html.match(/<details class="uninstall" id="uninstall">[\s\S]*?<\/details>/)[0];
  for (const way of ["Microsoft Store", "Setup file", ".msi", ".dmg", "Homebrew", "AppImage", ".deb", ".rpm"]) {
    assert.ok(section.includes(way), `uninstall steps for ${way}`);
  }
  // The steps must not need an edit at each release.
  assert.doesNotMatch(section, /\d+\.\d+\.\d+/);
});
