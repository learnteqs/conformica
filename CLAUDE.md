# Conformica — Project Context

> The single source of truth for any AI agent (Cowork / Claude Code) working on this project. Keep it short and high-signal — it is read every session.

**Status (2026-12-24):** Phase 1 is code-complete and CI-green on all three OSes. The maintainer chose to release it as `v1.0.0` (planned as `v0.1.0`) before the on-device sign-off is complete (`docs/decisions.md` 2026-12-24). Every remaining unticked Phase-1 box is a **human on-device check** (see the table under Sprint 8r in the sprint plan) that continues after the release and is recorded in `docs/release-signoff-v0.1.0.md`. Don't start Phase 2 until `v1.0.0` is published.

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

## Session workflow

1. Read this file, then `docs/conformica-sprint-plan.md` §1 (the binding protocol). Check `git log` and open PRs (`gh pr list`) for where the last session stopped.
2. Work the first sprint with unchecked tasks. Read the FSD sections for its FR ids first. If its unticked boxes are all human-gated, say so and don't try to tick them.
3. Per task: test first (against real fixtures for conformance logic) → minimum implementation → `npm run verify` green → Conventional-Commit → tick the box in the sprint plan **in the same PR**.
4. One PR per sprint off `main`, one commit per task. PR body names the task and FR ids. Never merge or tag; that's the maintainer.
5. Record every resolved ambiguity or deliberate deviation in `docs/decisions.md` (append-only: date · decision · why; supersede with a new entry, don't rewrite old ones).
6. For conformance/verdict logic, get an independent adversarial review (hunt false positives **and** false negatives) before calling it done. Solo review has repeatedly missed lies here.

## Commands

Toolchains are pinned: Rust via `rust-toolchain.toml` (installs on first build), Node via `.nvmrc` (**Node 24 / npm 11**; npm 10 crashes resolving the tree). Run `nvm use` first: each new shell may default to another Node.

```bash
npm ci                      # install (CI uses this; lockfile is authoritative)
npm run tauri dev           # run the app (dev CSP, has a console)
npm run verify              # EVERYTHING CI runs: typecheck, eslint, vitest, runtime/config/egress guards, vite build, cargo fmt --check, clippy -D warnings, cargo test
npm run verify:web          # just typecheck + lint + vitest
npm run verify:rust         # just fmt + clippy + cargo test
npx vitest run src/lib/fidelity        # the embedded-LMS fidelity suites
cargo test --manifest-path src-tauri/Cargo.toml <name>   # one Rust test
npm run perf                # headless NFR-04 metrics (release build, ignored tests)
npm run tauri build         # release bundle (strict prod CSP), used for on-device smoke
./scripts/smoke-fixtures.sh # zips the smoke fixtures to $TMPDIR
```

CI: `.github/workflows/verify.yml` runs `npm run verify` on ubuntu/macos/windows for every PR. `build.yml` runs the unsigned 3-OS bundle build when packaging config or lockfiles change. `release.yml` is the signed, gated release (maintainer only). `windows-store.yml` sends each published release to the Microsoft Store (`packaging/windows-store/`); on pull requests it only builds and tests the package. `mac-app-store.yml` makes the Mac App Store package (`packaging/mac-app-store/`) and publishes nothing.

## Conventions and gotchas

- **Fixtures:** in-repo fixtures are hand-rolled and MIT. Real authoring-tool/vendor packages never get committed; they go in the gitignored `fixtures-local/`.
- **Public repo hygiene:** no client names, client packages, credentials or internal links in code, commits, docs or PRs.
- **`host.html` is on-device-only.** Anything it relies on from scorm-again must be mirrored and pinned in a vitest (`capture.ts`, `fidelity.scorm2004.test.ts` request_valid seeding) or it's untested until the smoke.
- **scorm-again bump:** `npm run vendor:scorm-again` (the `verify:runtime` guard fails otherwise), then **diff a probe** of the error codes and seed read-backs the Rust rules and `host.html` depend on, old version vs new. A green fidelity suite only proves what it already asserts. Add pins for every change.
- **Tauri:** the Rust `tauri` crate and `@tauri-apps/api` must share major.minor (the CLI rejects a mismatch). A new minor is a pull request of its own that moves both sides, after reading the release notes: Dependabot holds it (see `decisions.md`).
- **Seeds must pass scorm-again's own validators.** A value Rust accepts but scorm-again's setter rejects silently drops. Canonicalize in Rust.
- **Report sections share one scope.** Every `build_report` section projects the report's scoped events, never the full log.
- **On-device vs CI:** `npm run verify` never launches a webview. Isolation (LCH-02), zero egress (APP-03), menus/file-association (APP-01), the multi-SCO walk and perf p95 are proven only by the runbooks in `docs/SMOKE.md` and `docs/smoke-checklist.md`, recorded in `docs/release-signoff-v0.1.0.md`.
- **Agent worktrees:** a worktree under `.claude/worktrees/` makes `eslint .` fail with "multiple candidate TSConfigRootDirs". Remove the worktree (or lint `src/`) before running the full verify locally.

## Key files

- `CLAUDE.md` — this file (agent context).
- `docs/conformica-pitch.md` — positioning / README source.
- `docs/conformica-architecture-phase1.md` — detailed Phase 1 architecture + diagram.
- `docs/conformica-fsd.md` — functional spec: numbered FRs with acceptance criteria. Cite FR ids in PRs; the FSD's acceptance criteria define "done".
- `docs/conformica-sprint-plan.md` — execution plan and progress tracker. Each session: find the first sprint with unchecked tasks and work it top to bottom per its protocol.
- `docs/decisions.md` — ADR log; read the entries for the area you touch before changing it.
- `docs/SMOKE.md`, `docs/smoke-checklist.md`, `docs/PERF.md` — on-device runbooks; `docs/release-signoff-v0.1.0.md` — the release gate record.
- `src-tauri/src/` — Rust modules (`ingest`, `manifest`, `runtime` = SCORM rules, `rules` = verdict, `coverage`, `report`, `flow` = multi-SCO nav, `content` = custom-scheme server, `nav` = navigation guard, `opened` = files the system opens the app with, `xmltext` = UTF-8/UTF-16 decoding of package XML). `src-tauri/runtime/` — `host.html` + vendored scorm-again served to the content frame.
