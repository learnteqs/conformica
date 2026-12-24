# Conformica — Architecture (Phase 1)

**Locked decisions**

- Cross-platform desktop app built on **Tauri** (pure Rust shell, single process — no separate backend binary).
- The native backend hosts an **in-process HTTP server (axum)** running as an async task on Tauri's Tokio runtime — a real localhost endpoint, not a separate binary.
- Frontend (the inspector UI) is **React/TypeScript** in the webview.
- **Rust owns all canonical session state and conformance verdicts.** The UI is a view; the content packages are clients.
- Phase 1 target: **SCORM 1.2 & SCORM 2004.**

---

## The spine

There is one backend (the Rust process) and two ways things reach it:

- **IPC** (Tauri `invoke` + events): the inspector UI talks to Rust this way. Always. Loading a package, fetching parse results, subscribing to the live event stream, exporting a report.
- **HTTP** (axum on `127.0.0.1`): the *content package* talks to Rust this way — but only for the specs that are HTTP by definition (xAPI, cmi5, AICC). SCORM doesn't use HTTP at all; see below.

A useful way to hold it: the **content** reaches the backend by whatever its spec dictates; the **UI** always reaches it by IPC. Everything converges on a single session-event store in Rust.

```
        ┌──────────────────────── Tauri process (Rust) ────────────────────────┐
        │                                                                       │
        │   Package ingestion  ──►  Session event store  ◄──  Conformance       │
        │   (unzip, detect,          (canonical state)        rule engine       │
        │    parse manifest)              ▲   ▲                                  │
        │                                 │   │                                  │
        │            ┌────────────────────┘   └───────────────┐                 │
        │            │ IPC events                  HTTP (axum) │                 │
        │            │                              127.0.0.1  │                 │
        └────────────┼─────────────────────────────────────────┼───────────────┘
                     │                                          │
        ┌────────────┴───────────── Webview ──────────────────┐ │
        │                                                      │ │
        │  Inspector UI (React/TS)                             │ │
        │   • manifest tree   • live call log                  │ │
        │   • CMI data browser   • conformance panel           │ │
        │                                                      │ │
        │  ┌──────────── content iframe (the SCO/AU) ────────┐ │ │
        │  │  SCORM: finds JS API in parent (scorm-again) ───┼─┘ │  (IPC)
        │  │  xAPI/cmi5/AICC: HTTP fetch to localhost ───────┼───┘  (HTTP)
        │  └─────────────────────────────────────────────────┘ │
        └───────────────────────────────────────────────────────┘
```

## How a package loads

1. User drops a `.zip`. Rust extracts it to a temp directory and **detects the format** (presence of `imsmanifest.xml` → SCORM/IMS CP; `cmi5.xml` → cmi5; AICC descriptor files `.crs/.au/.des/.cst`; `tincan.xml` → xAPI).
2. Rust **parses and validates** the manifest (Phase 1: `imsmanifest.xml`), producing the organization/item/resource tree, SCO launch URLs, sequencing info, and a list of validation findings. These go back to the UI over IPC.
3. The extracted files are served to the webview through a **second Tauri custom URI scheme** (a Rust protocol handler reads from the temp dir), giving content its own origin (`content://localhost` on macOS/Linux, `http://content.localhost` on Windows) distinct from the inspector's `tauri://` origin. The launch SCO is loaded into a **wrapper `<iframe>`** that is **same-origin to the SCO** (so SCORM-API discovery is synchronous) but **cross-origin to the inspector** (so the Same-Origin Policy denies content the inspector DOM). A navigation guard keeps content from replacing the inspector, and every app command requires a key that only the inspector holds. Isolation is therefore enforced by **cross-origin separation + the inspector key + a minimal Tauri v2 capability + a strict CSP**, not the iframe `sandbox` attribute — see the 2026-06-08 SPIKE and 2026-12-24 inspector-key entries in [`decisions.md`](decisions.md) for the full topology and why (a `sandbox` null origin would force `scorm-again`'s cross-frame proxy, which returns optimistic values and would make the LMS-fidelity checks lie).

## The SCORM data path (Phase 1)

SCORM content does **not** make HTTP calls. It walks the window tree looking for a JavaScript API object (`API` for 1.2, `API_1484_11` for 2004) and calls `LMSSetValue` / `SetValue` etc. on it.

- A **content-origin wrapper frame** (not the inspector window) instantiates **`scorm-again`** (`Scorm12API` / `Scorm2004API`) on its `window`, configured with **no commit URL** so it runs in log-everything mode rather than committing anywhere. Because the wrapper and the SCO share the content origin, the SCO discovers this API by the spec's parent/opener walk and calls it **synchronously**, as the SCORM API contract requires; the walk stops at the wrapper, before the cross-origin inspector boundary.
- Capture is a thin Conformica **shim wrapping each of the eight API methods** on the wrapper frame: it records `{function, args, returnValue, errorCode, timestamp}` around the real, already-resolved call, then forwards it to the inspector via an **origin-checked `postMessage`** (the wrapper has no IPC of its own — it is cross-origin to the inspector); the inspector relays it to Rust via **IPC**. We deliberately do *not* use `scorm-again`'s `.on()` events as the capture seam — they carry neither the return value nor the error code, and for get/set they fire inside the state guard, so an invalid-state call (e.g. `LMSGetValue` before `LMSInitialize`) emits no event, yet FR-S12-02/S20-02 require capturing exactly those (see [`decisions.md`](decisions.md)).
- Rust appends it to the canonical session store and runs the SCORM conformance checks. The UI re-renders from the same store, so the live call log, the CMI data-model browser, and the conformance panel are all views of one source of truth.

So in Phase 1, the flow is: **SCO → `scorm-again` API (same-origin wrapper frame, method-wrapped) → `postMessage` → inspector → IPC → Rust store → IPC events → UI.** axum is not on this path.

## The live-update mechanism (matters more in Phase 2)

When HTTP events *do* arrive (xAPI/cmi5/AICC), the axum handler writes them into shared app state via a `tokio::sync::broadcast` channel. The Tauri layer subscribes and re-emits them to the webview as Tauri events; the React UI listens and updates. Same destination as the SCORM IPC path — one store, one stream of events to the UI, regardless of how the content reached the backend.

## What Phase 1 actually builds vs. defers

Phase 1 is mostly an IPC story, because SCORM is. The honest consequence: **the axum server is scaffolded in Phase 1 but barely exercised** — stand up the process, bind the port, expose a health endpoint, prove the webview can reach it. The real LRS endpoints land in Phase 2 (xAPI/cmi5), reusing the exact same session store and broadcast plumbing.

**Phase 1 checklist**

1. Tauri scaffold: single window, React/TS frontend, Tokio runtime.
2. Drag-drop `.zip` → Rust unzip to temp → format detection → SCORM manifest parse + validation → results to UI over IPC.
3. Custom URI scheme serving extracted files to a sandboxed content iframe.
4. `scorm-again` integration in the parent frame (1.2 + 2004), listeners wired.
5. IPC bridge forwarding every API event to the Rust session store; SCORM conformance checks run there.
6. Inspector UI: manifest tree, live API-call log, live CMI data-model browser, conformance/validation panel.
7. Report export (Rust serializes session + verdicts → JSON, and an HTML report).
8. axum scaffold: bound to `127.0.0.1:<ephemeral>`, health endpoint, port handed to the webview at startup. (No spec endpoints yet.)

## The one wrinkle to plan for

When webview content calls `http://127.0.0.1:<port>` (Phase 2 onward), you'll deal with **CORS** — the content is served from the custom scheme, the request targets localhost. axum needs a permissive CORS layer for the local origin (`tower-http`'s `CorsLayer`), including preflight handling because xAPI requests carry auth and version headers. It doesn't touch Phase 1 (SCORM makes no HTTP calls), but design the server with it in mind so Phase 2 isn't a surprise.

## Likely crates

`tauri`, `axum`, `tower-http` (CORS), `tokio` (runtime + `broadcast`), `zip` (extraction), `quick-xml` or `roxmltree` (manifest parsing), `serde` / `serde_json` (state + report serialization). Frontend: React + TypeScript + `scorm-again`.
