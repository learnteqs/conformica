# Conformica — Project Context

> Drop this at the repo root (`CLAUDE.md`). Copy to `AGENTS.md` if you also use that convention.
> It is the single source of truth for any AI agent (Cowork / Claude Code) working on this project. Keep it short and high-signal — it is read every session.

## What this is

**Conformica** is a local-first, open-source **conformance lab for e-learning content** — "Wireshark/Postman for learning packages." Load any course package, watch every conversation it has with the LMS, and get told exactly where it conforms and where it breaks. Open-source initiative by Learnteq Solutions, MIT-licensed.

It supports (over time) SCORM 1.2/2004, xAPI, cmi5, and AICC. The unifying idea: every spec is just a different transport for content talking to the LMS, and Conformica's job is identical for all of them — intercept that conversation, show it live, validate it, export a conformance report.

See `docs/conformica-pitch.md` for the full positioning and `docs/conformica-architecture-phase1.md` for the detailed architecture.

## Locked technical decisions

- **Desktop app on Tauri**, pure Rust shell, **single process** — no separate backend binary, no sidecar.
- The backend hosts an **in-process HTTP server (axum)** as an async task on Tauri's Tokio runtime. A real localhost endpoint, used by the HTTP-based specs (xAPI/cmi5/AICC). Not a separate service.
- Frontend (inspector UI): **React + TypeScript** in the webview.
- **Rust owns all canonical session state and conformance verdicts.** The UI is a view; content packages are clients.
- SCORM runtime layer uses **`scorm-again`** (MIT) rather than reinventing it.

## Architecture in brief

One backend (the Rust process); two ways things reach it:

- **IPC** (Tauri `invoke` + events): the inspector UI ↔ Rust. Always. Load package, fetch parse results, subscribe to the live event stream, export report.
- **HTTP** (axum on `127.0.0.1`): the *content package* ↔ Rust, but only for specs that are HTTP by definition (xAPI/cmi5/AICC). SCORM uses neither — it finds a JS API object in the window tree (`scorm-again` provides it), and captured events reach Rust via IPC.

Rule of thumb: **content** reaches the backend by whatever its spec dictates; the **UI** always via IPC. Everything converges on one session-event store.

HTTP events (Phase 2+) flow: axum handler → `tokio::sync::broadcast` → Tauri `emit` → webview listener → React updates. Same destination as the SCORM IPC path.

## Current scope: Phase 1 (SCORM 1.2 & 2004)

Phase 1 is mostly an IPC story (SCORM makes no HTTP calls); axum is scaffolded but barely exercised until Phase 2.

1. Tauri scaffold: single window, React/TS frontend, Tokio runtime.
2. Drag-drop `.zip` → Rust unzip to temp → format detection → SCORM `imsmanifest.xml` parse + validation → results to UI over IPC.
3. Custom URI scheme serving extracted files to a sandboxed content iframe.
4. `scorm-again` integration in the parent frame (1.2 + 2004), listeners wired.
5. IPC bridge forwarding every API event to the Rust session store; SCORM conformance checks run there.
6. Inspector UI: manifest tree, live API-call log, live CMI data-model browser, conformance/validation panel.
7. Report export (Rust → JSON + HTML).
8. axum scaffold: bound to `127.0.0.1:<ephemeral>`, health endpoint, port handed to webview at startup. No spec endpoints yet.

**Known wrinkle for Phase 2:** webview content calling `http://127.0.0.1` triggers CORS (content served from custom scheme). Plan axum with a `tower-http` `CorsLayer` for the local origin, including preflight. Doesn't affect Phase 1.

## Roadmap

- **Phase 1** — SCORM 1.2 & 2004. (current)
- **Phase 2** — xAPI & cmi5 (shared embedded-LRS infrastructure; cmi5 = xAPI + launch orchestrator + statement rules).
- **Phase 3** — AICC (HACP listener; legacy/low-priority).

## Scope guardrails — what Conformica is NOT

- **Not an authoring tool.** It tests and inspects content; it does not create it.
- **Not a full LMS.** It provides just enough LMS-side behaviour to exercise and validate content.
- **Not a hosted service.** Runs locally; nothing is uploaded.

Do not let scope drift toward any of these. They are the crowded/expensive half and the reason similar projects die.

## Working style (for any agent on this repo)

Adapted from community CLAUDE.md behavioral guidelines (Karpathy-derived). These bias toward caution over speed; for trivial changes, use judgment.

- **Think before coding.** State assumptions explicitly. If a request has more than one reasonable reading, surface the options instead of silently picking one. If a simpler approach exists, say so. When something is unclear, stop and ask rather than guess — doubly so for *spec behaviour*, where a wrong guess produces a tool that lies about conformance, which is the one thing this project must never do.
- **Simplicity first.** Write the minimum that solves the problem; nothing speculative. No abstractions for single-use code, no configurability nobody asked for, no error handling for impossible cases. Keep the Rust shell thin (see Locked technical decisions). If 200 lines could be 50, rewrite it.
- **Surgical changes.** Touch only what the task requires. Don't refactor, re-style, or "improve" working code adjacent to your change; match the existing style even if you'd do it differently. Remove only the imports/variables your own change orphaned — flag pre-existing dead code, don't silently delete it. Every changed line should trace to the request.
- **Goal-driven execution.** Turn each task into a verifiable goal and loop until it passes. "Add manifest validation" → "write tests for malformed manifests, then make them pass." "Fix the SCO-discovery bug" → "write a failing test that reproduces it, then make it pass." For conformance logic especially, the success criterion is a passing test against real spec fixtures — never "looks right."

## Conventions

- License: **MIT** (matches the ecosystem, maximizes adoption).
- Language: Rust (backend), TypeScript/React (frontend). Keep the Rust shell thin; logic lives in well-typed modules.
- Follow the contribution conventions in `CONTRIBUTING.md` (branch from `main`, small focused PRs, Conventional Commits encouraged, passing tests and linters). This is a public community repo, so keep contributor-facing docs (README, CONTRIBUTING, CODE_OF_CONDUCT) clean and welcoming.
- A real maintenance commitment is part of the project's premise — the dead-RELOAD cautionary tale is *why* Conformica exists. Don't ship-and-abandon.

## Likely crates / deps

Rust: `tauri`, `axum`, `tower-http` (CORS), `tokio` (runtime + `broadcast`), `zip`, `quick-xml` or `roxmltree`, `serde` / `serde_json`.
Frontend: React, TypeScript, `scorm-again`.

## Key files

- `CLAUDE.md` — this file (agent context).
- `docs/conformica-pitch.md` — positioning / README source.
- `docs/conformica-architecture-phase1.md` — detailed Phase 1 architecture + diagram.
- `docs/conformica-fsd.md` — functional spec: numbered FRs with acceptance criteria. Cite FR ids in PRs; the FSD's acceptance criteria define "done".
- `docs/conformica-sprint-plan.md` — execution plan and progress tracker. Each session: find the first sprint with unchecked tasks and work it top to bottom per its protocol.
