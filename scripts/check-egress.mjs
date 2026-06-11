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
const content = readFileSync("src-tauri/src/content.rs", "utf8");
if (!content.includes("connect-src 'none'")) {
  fail("src-tauri/src/content.rs: the content CSP no longer carries connect-src 'none' — untrusted content could phone home (APP-03)");
}

if (failures.length) {
  console.error("Zero-egress guard FAILED (FR-APP-03):\n  - " + failures.join("\n  - "));
  process.exit(1);
}
console.log("Zero-egress guard OK: no outbound client dep; loopback-only bind; content connect-src 'none'.");
