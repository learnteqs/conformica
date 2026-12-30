// Headless regression guard for the FR-LCH-02 isolation INVARIANTS that live in
// JSON config rather than code. `npm run verify` never launches the app, so
// before this guard the entire IPC-isolation config surface was invisible to CI
// and enforced only by the manual 3-OS smoke (docs/decisions.md 2026-06-08/09).
//
// Nothing here re-proves the webview Same-Origin / no-IPC-injection behaviour —
// that is the smoke's job. These assertions pin the CONFIGURATION that behaviour
// rests on, so a future careless edit that would grant the content frame IPC,
// expose a global bridge, or let the inspector frame a foreign origin fails the
// build instead of silently shipping. Surfaced by the 2026-06-10 isolation audit.
//
// Run by `npm run verify` (cross-platform; pure file reads, no app launch).
import { readFileSync, readdirSync } from "node:fs";

const failures = [];
const fail = (msg) => failures.push(msg);
const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));
const sortedEq = (a, b) =>
  Array.isArray(a) &&
  Array.isArray(b) &&
  a.length === b.length &&
  [...a].sort().join("\u0000") === [...b].sort().join("\u0000");

// The three forms the content scheme takes across platforms (macOS/Linux
// `content://`, Windows `http://content.localhost`, and the `useHttpsScheme`
// form). The inspector must be able to frame exactly these and nothing else.
const CONTENT_FRAME_SRC = ["content:", "http://content.localhost", "https://content.localhost"];

/** Parse a CSP string into `directive -> source list`. */
function cspDirectives(csp) {
  const out = {};
  for (const part of String(csp).split(";")) {
    const tokens = part.trim().split(/\s+/).filter(Boolean);
    if (tokens.length) out[tokens[0]] = tokens.slice(1);
  }
  return out;
}

// ---- capabilities: IPC granted to the inspector window only (LCH-02a) --------
const capDir = "src-tauri/capabilities";
const capFiles = readdirSync(capDir).filter((f) => f.endsWith(".json"));
if (capFiles.length === 0) fail(`${capDir}: no capability files found`);

for (const file of capFiles) {
  const cap = readJson(`${capDir}/${file}`);
  const labels = [...(cap.windows ?? []), ...(cap.webviews ?? [])];
  if (labels.length === 0) fail(`${capDir}/${file}: grants to no window (expected ["main"])`);
  for (const label of labels) {
    if (label !== "main") {
      fail(`${capDir}/${file}: grants IPC to "${label}" — only "main" may have the bridge (LCH-02a)`);
    }
  }
  if (cap.remote !== undefined) {
    fail(`${capDir}/${file}: declares remote IPC access ("remote") — forbidden (LCH-02a)`);
  }
}

const def = readJson(`${capDir}/default.json`);
// Exact match, not "contains": adding fs/shell/http or a window-wide custom
// command must force a conscious update of this guard in the same diff.
if (!sortedEq(def.windows, ["main"])) {
  fail(`${capDir}/default.json: windows must be exactly ["main"], got ${JSON.stringify(def.windows)}`);
}
// Only what the inspector calls: a course page that reaches Tauri's bridge can use
// these too (plugin commands don't pass the inspector-key check), so nothing here may
// read or write a file, and nothing may be granted "just in case".
const PERMISSIONS = [
  "core:event:allow-listen",
  "core:event:allow-unlisten",
  "dialog:allow-open",
  "dialog:allow-message",
];
if (!sortedEq(def.permissions, PERMISSIONS)) {
  fail(
    `${capDir}/default.json: permissions must be exactly ${JSON.stringify(PERMISSIONS)}, ` +
      `got ${JSON.stringify(def.permissions)} — a new/broader permission widens IPC reach`,
  );
}

// ---- tauri.conf.json: no global bridge, no remote IPC, no scheme drift -------
const app = readJson("src-tauri/tauri.conf.json").app ?? {};

if (app.withGlobalTauri === true) {
  fail("tauri.conf.json: app.withGlobalTauri=true injects window.__TAURI__ into EVERY frame, incl. content");
}
if (app.security?.dangerousRemoteDomainIpcAccess !== undefined) {
  fail("tauri.conf.json: app.security.dangerousRemoteDomainIpcAccess grants IPC to a foreign origin — forbidden");
}
for (const win of app.windows ?? []) {
  // useHttpsScheme:true moves the content origin to https://, breaking the
  // http:// assumption baked into content_origin() (lib.rs) and the inspector's
  // exact origin-pin (App.tsx) — a silent isolation mismatch.
  if (win.useHttpsScheme === true) {
    fail(`tauri.conf.json: window "${win.label}" sets useHttpsScheme — would desync the content origin pin`);
  }
  // Tauri opens no new window unless told to, and nav.rs relies on it: window.open
  // and target="_blank" don't pass through the navigation guard.
  if (((win.onNewWindow ?? win["on-new-window"])?.action ?? "deny") !== "deny") {
    fail(`tauri.conf.json: window "${win.label}" sets onNewWindow — a course could open windows the navigation guard doesn't see`);
  }
  if (win.remote !== undefined) fail(`tauri.conf.json: window "${win.label}" declares a remote allow-list`);
}

const security = app.security ?? {};
for (const which of ["csp", "devCsp"]) {
  const d = cspDirectives(security[which]);
  // Dropping frame-src breaks framing the wrapper (Prime Directive 2); widening
  // it (e.g. to `*` or a remote https origin) would let the inspector frame —
  // and then postMessage-trust — an attacker-controlled origin.
  if (!sortedEq(d["frame-src"] ?? [], CONTENT_FRAME_SRC)) {
    fail(`tauri.conf.json: ${which} frame-src must be exactly ${JSON.stringify(CONTENT_FRAME_SRC)}, got ${JSON.stringify(d["frame-src"])}`);
  }
  if (!sortedEq(d["object-src"] ?? [], ["'none'"])) fail(`tauri.conf.json: ${which} object-src must be 'none'`);
  if (!sortedEq(d["base-uri"] ?? [], ["'self'"])) fail(`tauri.conf.json: ${which} base-uri must be 'self'`);
}
// unsafe-inline/eval is tolerated in devCsp (Vite HMR) but must never ship.
if (!sortedEq(cspDirectives(security.csp)["script-src"] ?? [], ["'self'"])) {
  fail("tauri.conf.json: production csp script-src must be 'self' only (no inline/eval)");
}

// ---- the navigation guard stays wired (LCH-02b) ------------------------------
// nav::guard() is the top-nav enforcement (src-tauri/src/nav.rs); its unit tests
// pass even if the plugin is never registered, so pin its presence in lib.rs —
// dropping it would silently remove the FR-LCH-02b defense.
const libRs = readFileSync("src-tauri/src/lib.rs", "utf8");
if (!libRs.includes("nav::guard()")) {
  fail("src-tauri/src/lib.rs: the nav::guard() plugin is not registered — the FR-LCH-02b navigation guard would be inert");
}

// ---- the inspector key stays wired (LCH-02a) ---------------------------------
// Rust refuses every app command without the key; its tests build their own handler,
// so pin that the real one is wrapped, and that the inspector calls commands through
// the module that sends the key.
if (!/\.invoke_handler\(\s*inspector::guard\(/.test(libRs)) {
  fail("src-tauri/src/lib.rs: the command handler is not wrapped in inspector::guard() — course content could call app commands");
}
for (const file of readdirSync("src", { recursive: true }).map((f) => f.replaceAll("\\", "/"))) {
  if (!/\.tsx?$/.test(file) || /\.test\.tsx?$/.test(file) || file === "lib/ipc.ts") continue;
  if (readFileSync(`src/${file}`, "utf8").includes('"@tauri-apps/api/core"')) {
    fail(`src/${file}: imports @tauri-apps/api/core directly — use lib/ipc.ts, which sends the inspector key`);
  }
}

// ---- the host.html capture caps stay in place (APP-04) -----------------------
// The runtime wrapper's source-side caps (a byte budget + per-value/arg caps)
// bound a call storm before it reaches the Rust deserialize. They have no unit
// test (the queue lives in runtime HTML), so pin their presence here — a reviewer
// sees the chosen numbers and they can't silently drift from the Rust budget.
const hostHtml = readFileSync("src-tauri/runtime/host.html", "utf8");
for (const token of ["MAX_CAPTURED_BYTES", "MAX_CAPTURED_VALUE_CHARS", "MAX_CALL_ARGS", "captureTruncated"]) {
  if (!hostHtml.includes(token)) {
    fail(`src-tauri/runtime/host.html: the source-side capture cap "${token}" is missing — a call storm could reach the Rust deserialize unbounded (APP-04)`);
  }
}

if (failures.length) {
  console.error("Isolation config guard FAILED (FR-LCH-02):\n  - " + failures.join("\n  - "));
  process.exit(1);
}
console.log(`Isolation config guard OK: ${capFiles.length} capability file(s) + tauri.conf.json CSP/IPC invariants hold.`);
