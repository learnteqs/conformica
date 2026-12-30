// Zero-egress-by-construction tripwire (FR-APP-03). Conformica is local-first:
// nothing a package does should leave the machine. The behavioural proof is the
// on-device packet capture (the human 3-OS smoke — see docs/decisions.md); this
// guard pins the SOURCE invariants that make that capture come up empty, so a
// future edit can't silently open an egress path. Pure file reads; run by
// `npm run verify`.
import { readFileSync } from "node:fs";

const failures = [];
const fail = (msg) => failures.push(msg);

// ---- no outbound HTTP/network CLIENT is a dependency --------------------------
// Phase 1 has only the loopback axum server (bind/listen) — no client. Adding a
// client crate is the realistic way egress gets introduced; refuse it here.
// (A transitive hyper via axum/tauri is a SERVER use; this guards DIRECT deps.)
const cargo = readFileSync("src-tauri/Cargo.toml", "utf8");
const deps = cargo.slice(cargo.indexOf("[dependencies]")); // direct deps section onward
const CLIENT_CRATES = ["reqwest", "ureq", "isahc", "surf", "curl", "attohttpc", "minreq", "hyper-tls"];
for (const crate of CLIENT_CRATES) {
  // Match a dependency line `crate = ...` / `crate.workspace`, not a substring.
  if (new RegExp(`(^|\\n)\\s*${crate.replace(/-/g, "\\-")}\\s*[=.]`).test(deps)) {
    fail(`src-tauri/Cargo.toml: outbound HTTP client crate "${crate}" is a dependency — Phase 1 must make no outbound requests (APP-03)`);
  }
}

// ---- the only listener binds loopback ----------------------------------------
const server = readFileSync("src-tauri/src/server.rs", "utf8");
if (!server.includes("Ipv4Addr::LOCALHOST")) {
  fail("src-tauri/src/server.rs: the embedded server's bind address is no longer Ipv4Addr::LOCALHOST — it must bind loopback only (APP-02/03)");
}
if (/Ipv4Addr::UNSPECIFIED|0\.0\.0\.0|Ipv6Addr::UNSPECIFIED/.test(server)) {
  fail("src-tauri/src/server.rs: a non-loopback (unspecified) bind address appears — the server must never bind a routable interface (APP-02/03)");
}

// ---- served content is egress-bounded by CSP ---------------------------------
// A course may read its own package in the background, and connect nowhere else. Both
// halves are pinned: the directive, and the two forms of the origin it is built from.
const content = readFileSync("src-tauri/src/content.rs", "utf8");
if (!/"connect-src ",\s*content_origin!\(\),\s*" data: blob:; ",/.test(content)) {
  fail("src-tauri/src/content.rs: the content CSP's connect-src is no longer exactly the content origin, data: and blob: — untrusted content could phone home (APP-03)");
}
const origins = [...content.matchAll(/macro_rules! content_origin \{\s*\(\) => \{\s*"([^"]*)"/g)].map((m) => m[1]);
if (origins.join(" ") !== "http://content.localhost content://localhost") {
  fail(`src-tauri/src/content.rs: the content origin is "${origins.join('", "')}" — connect-src may name only the app's own content scheme (APP-03)`);
}

// ---- the ways out that no content policy covers -------------------------------
// Windows, on every content response: no WebRTC, no connection hints.
if (!content.includes('CONNECTION_ALLOWLIST: &str = "(response-origin)"')) {
  fail("src-tauri/src/content.rs: the Connection-Allowlist is no longer exactly (response-origin) — a course could send data out over WebRTC (APP-03)");
}
// Windows, for the whole window: WebView2 may send the request of a navigation that the
// guard refuses (nav.rs), so whatever it sends goes to a proxy that doesn't exist. The
// app's own origins never get that far; `localhost` is the dev server.
const WINDOWS_ARGS = [
  "--webrtc-ip-handling-policy=disable_non_proxied_udp",
  "--proxy-server=http://127.0.0.1:9",
  "--proxy-bypass-list=<-loopback>;localhost",
];
for (const { label, additionalBrowserArgs = "" } of JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")).app.windows) {
  for (const arg of WINDOWS_ARGS) {
    if (!additionalBrowserArgs.split(" ").includes(arg)) {
      fail(`src-tauri/tauri.conf.json: window "${label}" doesn't pass ${arg} — a course's request could leave the machine on Windows (APP-03)`);
    }
  }
}
// macOS: WebKit's own switch, except in the Mac App Store version (webrtc.rs).
if (!/^    let builder = builder\.plugin\(webrtc::off\(\)\);$/m.test(readFileSync("src-tauri/src/lib.rs", "utf8"))) {
  fail("src-tauri/src/lib.rs: webrtc::off() is no longer registered — a course could send data out over WebRTC on macOS (APP-03)");
}
const store = JSON.parse(readFileSync("packaging/mac-app-store/tauri.conf.json", "utf8"));
if (!store.build?.features?.includes("mac-app-store")) {
  fail("packaging/mac-app-store/tauri.conf.json: the feature mac-app-store is no longer set — the Store version would carry a WebKit setting that Apple refuses");
}

if (failures.length) {
  console.error("Zero-egress guard FAILED (FR-APP-03):\n  - " + failures.join("\n  - "));
  process.exit(1);
}
console.log("Zero-egress guard OK: no outbound client dep; loopback-only bind; content connects to its own origin only; no WebRTC; dead proxy on Windows.");
