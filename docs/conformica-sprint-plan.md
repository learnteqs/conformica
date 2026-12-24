# Conformica — Sprint Plan (agent execution)

| | |
|---|---|
| **Purpose** | Execution plan for Claude Code to build Conformica, Phases 1–3 |
| **Version** | 0.1 — 2026-06-07 |
| **Inputs** | `CLAUDE.md` (working style — binding), `docs/conformica-fsd.md` (the FSD: FR ids + acceptance criteria), `docs/conformica-architecture-phase1.md` |
| **Framing** | Deliverable milestones, not time boxes. A sprint is done when its exit criteria are green, never before. Sprints are sequential. |

---

## 1. How to use this plan (instructions to Claude Code)

**Session start ritual.** Read `CLAUDE.md`, then this file. Find the current sprint: the first sprint with unchecked tasks. Read the FSD sections for that sprint's FR ids before writing any code. Check `git log` and open PRs to see where the last session stopped.

**Task workflow.** Work one task at a time, top to bottom within the sprint:

1. Restate the task as a verifiable goal (per CLAUDE.md: "write tests for X, then make them pass").
2. Write the failing test(s) first — for conformance logic, against real fixture packages, never "looks right".
3. Implement the minimum that passes. No speculative abstraction, no drive-by refactors.
4. Run the full verify suite (`npm run verify`, defined in Sprint 0). All green before commit.
5. Commit (Conventional Commits), branch per task, small focused PR. PR description names the task and FR id(s).
6. Tick the task's checkbox in this file **in the same PR** — this file is the progress tracker.

**Definition of Done (every task).** Tests written first and green; verify suite green; only files the task requires touched; FR acceptance criteria from the FSD satisfied or explicitly deferred with a note here; new conformance rules ship with one passing and one failing fixture (FSD NFR-07).

**Escalation rule.** If spec behaviour is ambiguous, or a task seems to require violating a locked decision or scope guardrail — **stop and ask** (CLAUDE.md). Record every resolved ambiguity in `docs/decisions.md`. Never weaken a rule or a test to make it pass; a tool that lies about conformance is the one failure this project cannot have.

**SPIKE tasks** are time-boxed investigations of the riskiest unknowns. Their deliverable is a written conclusion in `docs/decisions.md` (and throwaway code discarded), not production code. Do spikes before the tasks that depend on them.

**Stretch tasks** are optional within the sprint; skip them if exit criteria are otherwise green and note the skip.

---

## 2. Phase 1 — SCORM 1.2 & 2004

### Sprint 0 — Bootstrap

**Goal:** a building, CI-verified Tauri skeleton on all three OSes — the walking skeleton everything else lands in.
**FRs:** APP-01 (shell), APP-02 (Phase-1 part: health endpoint).

- [x] Scaffold Tauri (single window) + React/TS (Vite). `npm run tauri dev` boots a placeholder three-pane inspector layout (tree | stage | log).
- [x] Module layout: `src-tauri/` stays a thin shell; logic in well-typed Rust modules — `ingest`, `manifest`, `session`, `rules`, `report`, `server`. Frontend in `src/`.
- [x] axum scaffold as async task on Tauri's Tokio runtime: bind `127.0.0.1:<ephemeral>`, `/health`, port handed to webview at startup. Tests: webview fetches `/health` → 200; an external-interface connection attempt fails (APP-02 acceptance — loopback only).
- [x] `npm run verify`: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `eslint`, `tsc --noEmit`, `vitest`. One command, used by every later task.
- [x] GitHub Actions: verify matrix on ubuntu/macos/windows (document Linux webkit prerequisites).
- [x] `fixtures/` layout + a fixture-builder helper that assembles hand-rolled packages into zips at test time.
- [x] Seed `docs/decisions.md` (one-line ADRs: date, decision, why).
- [x] Repo chore: README/CLAUDE.md link to `docs/*.md` but the files live at repo root — reconcile (move the md docs into `docs/` and fix links, or fix the links; pick one, apply consistently).

**Exit:** CI green on all three OSes; dev app boots; `/health` reachable from the webview.

### Sprint 1 — Ingestion and format detection

**Goal:** drop a zip, get it safely extracted, identified, and any problems reported as findings.
**FRs:** ING-01, ING-02, ING-03 (SCORM arm), ING-05, VAL-07 (findings model), SES-03 (hashing part).

- [x] Findings core types in Rust (stable rule id, severity, message, location, spec citation) + serde. This is the foundation every later rule uses — match FSD VAL-07.
- [x] `load_package` IPC command wired to drag-drop and file picker; progress state to UI ≤ 200 ms (ING-01 acceptance).
- [x] Extraction to per-package temp dir: nested dirs, UTF-8 names, large files; **zip-slip rejection test first**; cleanup on close/exit + orphan sweep on start (ING-02).
- [x] Ingestion error findings: truncated zip, encrypted zip, unreadable entry — distinct findings, app stays usable (ING-05 fixtures).
- [x] Format detection from descriptors → spec + version; unknown → "format not recognized" finding listing what was looked for; recognized-but-unimplemented → "not yet supported" (ING-03).
- [x] Package SHA-256 recorded at load (SES-03 part).
- [x] Minimal UI: load flow + findings list.

**Exit:** hostile-zip fixture matrix green (a traversal entry provably cannot escape the temp dir); detection fixtures for SCORM 1.2/2004 pass; cmi5/xAPI/AICC fixtures report "not yet supported".

### Sprint 2 — Manifest parsing and static validation

**Goal:** any `imsmanifest.xml` becomes a validated tree with a deterministic findings list.
**FRs:** VAL-01, VAL-02, VAL-03, VAL-07 (acceptance).

- [x] Parse to organizations → items → resources (roxmltree or quick-xml): SCO/Asset typing, launch URL = resource `href` + `xml:base` + item `parameters` (VAL-01).
- [x] Version detection from `schemaversion`/namespaces (1.2 vs 2004 editions).
- [x] Structural validators, all-findings-in-one-pass (no first-error abort): malformed XML, missing `<organizations>`, dangling `identifierref`, missing `href`, duplicate identifiers. One passing + one failing fixture per rule.
- [x] File inventory: missing referenced file = error; present-but-unreferenced = info (VAL-02).
- [x] Parse `imsss:sequencing` for display only — no execution (VAL-03; execution boundary is FSD FR-S20-08).
- [x] `get_manifest` IPC; determinism test: same package twice → byte-identical findings (VAL-07 acceptance).

**Exit:** malformed-manifest corpus produces the expected findings snapshot; clean 1.2 and 2004 manifests produce zero error findings.

### Sprint 3 — Content serving and launch stage

**Goal:** a SCO renders inside a sandboxed iframe, served by the custom scheme, launched from the manifest tree.
**FRs:** LCH-01, LCH-02, LCH-03, UI-01, UI-05 (stage).

- [x] SPIKE: custom URI scheme + sandboxed iframe behaviour on Windows/macOS/Linux webviews (MIME quirks, scheme name casing, iframe sandbox flags). Conclusion → `docs/decisions.md`.
- [x] Custom-scheme protocol handler: serves only the active package's temp dir; path-escape requests 404; correct `Content-Type` for html/js/css/json/xml/images/audio/video/fonts (LCH-01, tests include escape attempts).
- [ ] Sandboxed iframe stage. **Hostile fixture test:** content cannot reach Tauri IPC, navigate top, or read inspector DOM (LCH-02).
- [x] Manifest tree panel: type badges, launchability, validation status, metadata on select (UI-01); click-to-launch; default = first launchable item of default organization (LCH-03).
- [ ] A static (API-less) SCO with relative assets renders correctly.

_Status (2026-06-10, see the LCH-02 entry in `docs/decisions.md`):_ the cross-origin isolation model is proven on macOS/WKWebView; its config invariants and the postMessage source-pin are now CI-guarded (`scripts/check-config.mjs`, `src/lib/bridge.ts`), and the relative-assets SCO is served-side tested (`content.rs`). The hostile fixture now exercises the activated top-nav **write**, not just the cross-origin read, and a webview **navigation guard** (`src-tauri/src/nav.rs`) now refuses top-nav to any non-inspector/non-content origin (the enforcement decision, option a — see the LCH-02 entry). What still gates ticking these boxes is purely on-device: the **Windows + Linux** legs of the 3-OS smoke must confirm the guard intercepts the write and doesn't break content loading.

**Exit:** hostile-content tests green; 500-item manifest tree renders without jank; **human checkpoint #1** — visual review of tree + stage.

### Sprint 4 — SCORM runtime capture spine

**Goal:** every API call a SCO makes lands in the Rust session store and appears live in the UI — the product's spine, end to end.
**FRs:** S12-01, S12-02, S20-01, S20-02, SES-01, SES-02, SES-03 (zip packages), UI-02 (basic).

- [x] SPIKE: `scorm-again` cross-frame proxy with the sandboxed iframe + custom scheme (riskiest integration in Phase 1). If sandbox flags must change, **stop and escalate** before relaxing LCH-02. → Conclusion: use the in-frame `Scorm12API`/`Scorm2004API` on the wrapper (NOT the cross-frame proxy); capture wraps the 8 methods; bridge via `postMessage` → IPC; sandbox unchanged. See `docs/decisions.md`.
- [x] Instantiate `Scorm12API` / `API_1484_11` in the parent frame, **no commit URL** (S12-01, S20-01).
- [x] JS bridge: every scorm-again event → IPC → Rust (batching allowed, ordering preserved).
- [x] Session store: ordered events with seq, timestamp, transport, session id, payload (SES-01); webview-reload reconstruction test.
- [x] Live stream Rust → UI ≤ 150 ms; 100-call burst ordering test (SES-02); basic call log panel (UI-02).
- [x] Invalid-state calls answered with spec-correct errors *and* captured as findings: 1.2 GetValue-before-init → `""`+301; 2004 → 122; Terminate-before-Initialize → 112 (S12-02, S20-02).
- [x] Self-test SCO harness: a scripted SCO fixture that drives arbitrary API call sequences so Rust-side assertions can verify capture and responses. This harness is the test vehicle for Sprints 5–6.

**Exit:** a reference SCO (1.2 and 2004) completes Initialize→Terminate with every call visible live and in the store; self-test harness operative in CI.

### Sprint 5 — Data model, LMS fidelity, persistence

**Goal:** the embedded LMS side is spec-correct enough to test content against truth.
**FRs:** S12-03, S12-05, S20-03, S20-05, SES-05, LCH-04, LCH-05, UI-03.

- [x] SCORM 1.2 CMI model complete: mandatory groups (`cmi.core.*`, `suspend_data` SPM 4096, `launch_data`) + optional groups; read/write/type/vocabulary enforcement — error-code matrix tests (402/403/404/405) (S12-03).
- [x] SCORM 2004 model complete: `score.scaled` range, ISO-8601 durations, `suspend_data` SPM 64,000, typed interactions, objectives, `adl.nav.request_valid.*` reads (S20-03; 2004 error-code matrix incl. 351/391 diagnostics). _(`adl.nav.request_valid.*` reads deferred to the sequencing phase — see `decisions.md` 2026-06-09.)_
- [x] Initialization from manifest + configured learner: 1.2 — `<adlcp:masteryscore>` → `cmi.student_data.mastery_score`, `<adlcp:datafromlms>` → `cmi.launch_data`; 2004 — `adlcp:dataFromLMS` → `cmi.launch_data`, `imsss:minNormalizedMeasure` and `completionThreshold` honored; identity → student/learner id+name, editable between sessions only (S12-05, S20-05, LCH-05). _(`completionThreshold` → `cmi.completion_threshold` and the primary objective's `minNormalizedMeasure` → `cmi.scaled_passing_score` (gated on `satisfiedByMeasure="true"`) are now seeded — the Phase-1 audit corrected the earlier deferral, which had wrongly conflated reading-to-initialize (in scope per FR-S20-05) with sequencing execution (out of scope per S20-08); see `decisions.md` 2026-06-09, superseded note.)_
- [x] `session_time` → `total_time` accumulation; suspend/resume (`entry="resume"`, restored `suspend_data`) and reset-to-fresh-attempt, reset logged as event (SES-05).
- [x] Lifecycle controls: terminate, force-kill → abnormal-termination session + never-terminated finding, relaunch (LCH-04).
- [x] CMI data browser: live values, per-element write history, permission display, change flash (UI-03).
- [x] **LMS-side self-test SCOs (1.2 + 2004)** probing defaults, error strings, and the full read/write matrix — must pass 100% (the FSD fidelity acceptance; these fixtures are the project's anti-lying keystone).

**Exit:** both self-test SCOs 100%; suspend/resume/reset fixture green; **human checkpoint #2** — CMI browser walkthrough with a real authoring-tool package.

### Sprint 6 — Conformance engine and SCORM rule sets

**Goal:** findings become verdicts: the rule engine with coverage honesty, plus the full SCORM rule sets.
**FRs:** CNF-01..05, S12-04, S20-04, S20-06, UI-04.

- [x] Rule engine in Rust: rules as declared units (title, severity, citation), enumerable registry, dev `--list-rules` surface (CNF-01). _Ids keep the shipped descriptive `RT-*`/`VAL-*`/`ING-*` convention, not the FSD's `<SPEC>-<area>-<nnn>` sketch — CNF-01 forbids re-meaning a shipped id (see `decisions.md`)._
- [x] Severity/verdict model as a pure function over findings+coverage; truth-table unit tests (CNF-02).
- [x] Coverage tracking: which rule areas ran, which data-model elements were exercised, what wasn't (CNF-03 — verdicts are always coverage-qualified).
- [x] Attribution: content vs package vs environment findings; uncertain → warning with both-sided wording (CNF-04); fixture review of every rule's attribution (the replay goldens carry each finding's attribution).
- [x] Replay determinism: recorded session → engine → byte-identical findings, run in CI (CNF-05).
- [x] SCORM 1.2 rule set per FSD S12-04 (lifecycle legality, status vocabulary, exit/entry consistency, SPM overruns, mastery-score analysis) — per-rule passing+failing in the runtime unit tests + end-to-end recorded-session fixtures.
- [x] SCORM 2004 rule set per FSD S20-04 + navigation request capture (S20-06). _`request_valid.*` reads stay scorm-again's flow-only default in Phase 1 (not faked); the truthful answers for the real nav model land with multi-SCO flow in Sprint 7 (S20-07)._
- [x] Conformance panel UI: grouped findings, jump-links to triggering events, live verdict header, explicit zero-findings state (UI-04).

**Exit:** full rule corpus green; clean reference SCOs yield zero error findings; determinism test in CI.

### Sprint 7 — Reports, multi-SCO navigation, inspector completion

**Goal:** a session becomes a shareable artifact; multi-SCO courses are walkable; the inspector reaches its Phase-1 shape.
**FRs:** REP-01, REP-02, REP-03, S20-07, S20-08, SES-04, UI-02 (full), UI-06, UI-07, ING-07 (stretch).

- [x] JSON report: versioned schema published in-repo, exports validate in CI, verdict recomputable from findings alone (REP-01).
- [x] HTML report: single file, inline CSS, zero external references (lint test), readable without JS (REP-02).
- [x] Export scope selection: sessions to include, full-log embedding, identity note (REP-03). _UI exposes the full-log toggle + JSON/HTML/copy; the session picker is the model's `SessionScope` (current default) — the multi-session picker surfaces with the session switcher (SES-04)._
- [x] Multi-SCO flow navigation: continue/previous/choice in tree order; 3-SCO linear course walkable end to end → three sessions (S20-07). Update `adl.nav.request_valid.*` answers to reflect the now-real navigation model so Sprint 6's S20-06 stays truthful (regression test). _Two PRs (see the S20-07 entries in `docs/decisions.md`): PR 1 = the flow-only nav model (`flow.rs`: `flow_items`/`nav_validity`/`resolve_nav`) + IPC, adversarially reviewed (two `request_valid`↔resolve invariant breaks found & fixed via the determinate-id rule); PR 2 = the orchestration (`host.html` seeds the truthful `request_valid` before the SCO loads — 2004 only; the inspector auto-advances on a clean terminate with a pending nav request) + a 3-SCO fixture (`fixtures/scorm2004/multi-sco`). The model + `request_valid` truthfulness are unit-tested (incl. against the fixture); the webview walk is an on-device smoke (`docs/SMOKE.md` §5). Finding: scorm-again validates `adl.nav.request` by FORMAT only, so `request_valid` is informational (content reads it) — not verdict-coupled; we do not run scorm-again's SN engine (S20-08)._
- [x] Sequencing honesty notice: packages declaring sequencing get the verbatim "sequencing declared but not exercised — navigation tested in flow-only mode" notice in coverage; no sequencing verdicts (S20-08 — test asserts the exact FSD text).
- [x] Session history: browse past sessions read-only; export any subset (SES-04). Session-control surface; every control writes an audit event (UI-06). _Two PRs (see the SES-04 entries in `docs/decisions.md`): PR 1 made conformance evaluation honor an arbitrary session scope (engine + `get_session_history` + honest `All`/`Ids` subset export, adversarially reviewed — one scope-claim leak found & fixed); PR 2 added the history switcher (chips colored by per-session verdict; select a past one → log read-only + lifecycle controls/learner disabled), the export-scope picker (current/all/selected), and the UI-06 audit (a `SessionStart` marker records the launch + learner identity). The data-model browser stays live-scoped; the read-only-browse + subset-export interactions are an on-device visual check (no e2e harness)._
- [x] Log filters (text/severity/kind/session, composing), 10k-event capacity, global search, copy-as-JSON (UI-02 full, UI-07). _10k handled by a 1000-row render cap with an honest "showing latest N of M" banner (the store keeps every event; filters/search narrow) — true windowed virtualization deferred if a real package needs it._
- [x] Stretch: recent-packages list (ING-07).

**Exit:** JSON+HTML report pair validates for a multi-session run; 3-SCO walkthrough test green; **human checkpoint #3** — read the HTML report cold and judge if a vendor would accept it.

### Sprint 8 — Phase-1 hardening and release

**Goal:** v1.0.0 (planned as v0.1.0) ships: robust against hostile packages, verified private, packaged for three OSes.
**FRs:** APP-01 (complete), APP-03, APP-04, NFR verification.

- [ ] Hostile/fuzz package suite (malformed zips, manifests, runtime call storms): zero process aborts — any package-induced crash is release-blocking (APP-04).
  _Status (2026-06-11, see the APP-04 entry in `docs/decisions.md`):_ a multi-agent fuzz-corpus pass fixed four OOM/hang gaps (roxmltree node cap, namespace-recovery size gate, zip name/depth cap, runtime capture budget + truncation) and added a Rust + TS proving suite asserting zero abort on the corpus. The one piece still on-device is the `host.html` call-count cap (runtime HTML, smoke-validated).
- [ ] Zero-egress test: packet capture over a full SCORM session shows no outbound traffic (APP-03). _(Status 2026-06-11: zero-egress-by-construction is now CI-guarded — `scripts/check-egress.mjs` (`verify:egress`) pins no-HTTP-client / loopback-only bind / content `connect-src 'none'`, on top of the existing runtime loopback + CSP tests. The literal packet-capture acceptance is on-device; the runbook is in `docs/SMOKE.md`.)_
- [ ] Performance checks scripted per NFR-04: cold start, 100 MB ingest, event latency p95, 10k-event navigation. _(Status 2026-06-11: headless metrics scripted as `npm run perf` (100 MB ingest ≈ 0.1 s, 10k-event projection ≈ 0.002 s — both far under budget), with the 10k-event data layer gated for correctness in `npm run verify`. Cold start / event-path p95 / UI-during-ingest are on-device — procedure + budgets in `docs/PERF.md`.)_
- [ ] Shell completion: native menus, about dialog with license inventory, OS file-association for package zips (APP-01, NFR-08). _(Status 2026-06-11: native menus (File/Edit/Tools/Help) wired to the existing actions; About dialog/NFR-08 done; file-association is opt-in via Tools ▸ "Register Open With for .zip" — runtime registration on Windows/Linux, with macOS honestly declining (bundle-declared only). Menu rendering + the OS registration are on-device — see `docs/SMOKE.md` §3.)_
- [x] Packaging: installers/bundles for Windows/macOS/Linux from CI. _(2026-06-11: two workflows — `release.yml` (tag / dispatch, behind the protected `release` environment) builds a **universal-macOS `.dmg` (signed + notarized), Ubuntu-22.04 AppImage/`.deb`, and Windows `.msi`/`.exe`** via `tauri-action` into a **draft pre-release**, with accurate notes; `build.yml` runs the **same unsigned 3-OS bundle build** on demand + whenever packaging config changes, uploading the installers as workflow artifacts — so a `tauri.conf`/bundle-config regression is caught in CI (not at release time) and a build can be grabbed without cutting a release. End-to-end signing/notarization + the published draft remain the human release act — dry-run procedure in `docs/SMOKE.md` §4. Windows Authenticode signing is a separate follow-up.)_
- [x] Docs: README build-from-source finalized (it's marked provisional), short user quickstart. _(2026-06-11: build-from-source confirmed + a "no pre-built binaries yet / CI on 3 OSes" note; added a Quickstart covering the Phase-1 SCORM load → launch → inspect → export flow.)_
- [ ] Release `v1.0.0` (planned as `v0.1.0`). _(2026-12-24: the maintainer chose to publish it before the human sign-off is complete; the on-device checks continue in `release-signoff-v0.1.0.md`.)_

**Exit:** **FSD §6 phase gate** — every Phase-1 Must FR's acceptance tests green in CI; **human checkpoint #4** — manual smoke on all three OSes with real-world packages.

### Sprint 8r — Revival (2026-11, after ~5 months idle)

**Goal:** bring the toolchain and dependencies current, keep CI green on all three OSes, and close any Phase-1 work an agent can close. No new scope (Phase 1 only).

- [x] Rust pin 1.96.0 → 1.100.1; Rust deps refreshed (tauri 2.12.x, zip 2 → 9, roxmltree 0.21, sha2 0.11, jsonschema 0.63). zip 9's fallible entry name is an archive finding, not a false zip-slip.
- [x] Node pin 22 → 24 (npm 10 arborist crash); npm deps refreshed incl. majors (eslint 10, vite 8, vitest 5, jsdom 29, TypeScript 6.0). `npm audit` 19 → 0.
- [x] scorm-again 3.0.5 → 3.5.0, with the LMS behaviour diff probed and pinned in the fidelity suites.
- [x] Fix: `request_valid.choice` seed never reached content (every target read `"false"`). `host.html` now seeds `{target=ID}` keys; mirrored and pinned by a fidelity test (FR-S20-06).
- [x] CI green on ubuntu/macos/windows (`verify` + the unsigned 3-OS `build`).
- [x] Decision log, SMOKE §5 and CLAUDE.md updated (commands, workflow, conventions).

All three entries are dated 2026-11-28 in `docs/decisions.md`.

**Remaining unticked Phase-1 boxes are all human-gated. An agent cannot tick them:**

| Box | Waiting on |
|---|---|
| Sprint 3 — hostile iframe stage (LCH-02) | Windows + Linux legs of `SMOKE.md` §1 / `smoke-checklist.md` A1 |
| Sprint 3 — static SCO with relative assets | `smoke-checklist.md` A2 on Windows + Linux |
| Sprint 8 — APP-04 fuzz suite | the `host.html` call-count cap, observed on-device |
| Sprint 8 — APP-03 zero egress | one packet-capture session (`SMOKE.md` §2) |
| Sprint 8 — NFR-04 perf | cold start / event p95 / UI-during-ingest on-device (`PERF.md`) |
| Sprint 8 — APP-01 shell completion | menus + Open-With registration per OS (`SMOKE.md` §3) |
| Sprint 8 — release `v1.0.0` | the filled `release-signoff-v0.1.0.md` (go/no-go) |

The June macOS smoke results (`smoke-checklist.md`) predate scorm-again 3.5.0, Tauri 2.12 and the `request_valid` fix, so the macOS column of the sign-off sheet needs a fresh run too.

---

## 3. Phase 2 — xAPI & cmi5

### Sprint 9 — HTTP spine (axum grows up)

**Goal:** the content→HTTP→store→UI path works end to end with auth, versioning, and CORS — before any LRS semantics.
**FRs:** APP-02 (CORS), LRS-06, LRS-07, LRS-09.

- [ ] CORS layer (`tower-http`) for the custom-scheme origin including preflight with auth/version headers — the known wrinkle [ARCH]; integration test: OPTIONS preflight from in-iframe `fetch` succeeds (APP-02).
- [ ] Basic auth: per-package generated credentials shown in inspector, regenerated each load, never persisted outside the session store; 401 + finding on bad credentials (LRS-07).
- [ ] `X-Experience-API-Version` middleware: 1.0.0–1.0.3 accepted, others/absent → 400 + finding (LRS-06).
- [ ] HTTP capture middleware: every request/response (method, path, headers, body, status, duration) → session store via `tokio::sync::broadcast` → Tauri emit → UI, same destination as IPC events [ARCH] (LRS-09).
- [ ] Raw-HTTP detail view in the log panel.

**Exit:** a dummy endpoint's traffic — from both in-iframe fetch and same-machine curl — appears live in the inspector with auth enforced and preflight passing.

### Sprint 10 — LRS statements

**Goal:** the statements resource, fully conformant.
**FRs:** LRS-01, LRS-02, LRS-03.

- [ ] Statement model + structural validation (IFI rules, IRIs, UUIDs, timestamps, score ranges, context constraints, SubStatements); rejects are 400 + captured finding (LRS-02). Test: malformed-statement corpus rejected item-for-item, valid corpus accepted item-for-item.
- [ ] `PUT`/`POST`/`GET`/`HEAD /statements`: id semantics (client UUIDs, conflicting duplicate → 409, true duplicate idempotent), filters, `more` paging, `format` ids/exact/canonical (LRS-01). Filtered-GET results compared against reference-implementation results on shared fixtures.
- [ ] Voiding semantics incl. void-of-void no-op (LRS-03).
- [ ] Statement viewer in the inspector (verb/actor/object summary → full JSON).

**Exit:** statements fixture suite green; raw HTTP for any statement reachable in ≤ 2 clicks (LRS-09 acceptance).

### Sprint 11 — LRS documents and ancillary resources

**Goal:** the rest of the LRS surface.
**FRs:** LRS-04, LRS-05, LRS-08 (Should).

- [ ] State API with activity/agent/registration partitioning and POST merge semantics (LRS-04).
- [ ] Activity Profile + Agent Profile with the full ETag conditional-request matrix (LRS-04).
- [ ] `/about`, `/activities`, `/agents` (canonical activity, expanded Person) (LRS-05).
- [ ] Attachments: multipart round-trip, sha2 verification, `attachments=true` retrieval (LRS-08; signature validation stays deferred — Could).

**Exit:** document-API fixture matrix green including stale/absent/matching ETags.

### Sprint 12 — xAPI package testing

**Goal:** drop a tincan bundle, watch it talk to your own LRS.
**FRs:** ING-03 (xAPI arm), VAL-05, XAP-01, XAP-02, XAP-03, UI-03 (xAPI views).

- [ ] Detection arm + `tincan.xml` validation (convention-level findings; unusable launch URL = error) (ING-03, VAL-05).
- [ ] Launch with conventional query params (`endpoint`, `auth`, `actor`, `activity_id`, `registration`) → embedded LRS (XAP-01).
- [ ] xAPI session rules per FSD XAP-02 (registration/actor consistency, ordering sanity, duplicate ids, verb-IRI format) — per-rule fixtures.
- [ ] Ad-hoc LRS mode: endpoint+credentials panel, no package required, loopback only (XAP-03; curl demo test).
- [ ] Data browser xAPI views: statement stream by registration, State/Profile documents (UI-03 light-up).

**Exit:** a reference tincan course runs end to end with live statements; ad-hoc curl statement appears with full validation.

### Sprint 13 — cmi5 launch and registrations

**Goal:** the cmi5 LMS half: course structures, launch orchestration, registrations.
**FRs:** ING-03 (cmi5 arm), ING-04, VAL-04, CM5-01, CM5-02.

- [ ] Detection arm + multi-descriptor prompt (dual cmi5+SCORM packages: user chooses, choice recorded in session and report) (ING-03, ING-04).
- [ ] `cmi5.xml` validation: schema, IRI AU ids, `moveOn`/`launchMethod`/`masteryScore` ranges, referenced files (VAL-04).
- [ ] Launch orchestration: write `LMS.LaunchData` State document; build launch URL (`endpoint`, `fetch`, `actor`, `registration`, `activityId`); emit the LMS-side `launched` statement; one-time fetch token — second fetch → spec error + finding (CM5-01, CM5-03 LMS side).
- [ ] Registration management: new/continue per learner+course; registrations scope State docs and statement context (CM5-02).

**Exit:** a conformant AU completes launch→`Initialized`→…→`Terminated`; token re-fetch test green; two registrations provably isolated.

### Sprint 14 — cmi5 rules and Phase-2 release

**Goal:** cmi5 statement rules complete; one report format across all live specs; v0.2.0.
**FRs:** CM5-03, CM5-04, CM5-05, REP-04.

- [ ] Defined-statement rule set: verb cardinalities (one `initialized`/`terminated` per session; ≤ one `completed`, ≤ one `passed` per registration; no `failed` after `passed`), cmi5 category context + session id, `masteryScore` vs `score.scaled`, LMS-side `satisfied` emission; cmi5-allowed statements exempted (CM5-03) — per-rule fixtures.
- [ ] Launch modes Normal/Browse/Review with mode rules (e.g., `passed` in Browse → finding) (CM5-04).
- [ ] `moveOn` progression view across the registration (CM5-05).
- [ ] Report uniformity: same JSON schema + HTML template for SCORM/xAPI/cmi5 — schema validates all without forks (REP-04).
- [ ] Phase-2 hardening pass (fuzz the HTTP surface; zero-egress re-run) → tag `v0.2.0` after human sign-off.

**Exit:** cmi5 rule corpus green; one schema validates reports of every live spec; **human checkpoint** — multi-OS smoke incl. a real cmi5 course.

---

## 4. Phase 3 — AICC

### Sprint 15 — AICC ingestion and HACP listener

**Goal:** AICC courses load (zip or loose files) and complete an HACP round trip.
**FRs:** ING-03 (AICC arm), ING-06, VAL-06, AIC-01, AIC-02, SES-03 (directory hashing).

- [ ] Detection arm + folder/`.crs` ingestion; deterministic cross-platform directory hashing (ING-03, ING-06, SES-03).
- [ ] Structure-file parsing and cross-validation (`.crs/.des/.au/.cst`, optional `.ort/.pre/.cmp`): consistent course id, AU cross-references, level counts (VAL-06).
- [ ] HACP endpoint: form-encoded `GetParam`/`PutParam`/`PutComments`/`PutInteractions`/`PutObjectives`/`ExitAU`; INI-style responses (`error=`, `error_text=`, `version=`, `aicc_data=`); unknown command → spec error + finding (AIC-01).
- [ ] Launch with `AICC_URL`/`AICC_SID`; unguessable single-session ids; first `GetParam` returns core data initialized from structure files + learner (AIC-02).

**Exit:** reference HACP AU completes GetParam→PutParam→ExitAU with traffic live in the inspector.

### Sprint 16 — AICC data, rules, and Phase-3 release

**Goal:** AICC conformance complete; full-product regression; v0.3.0.
**FRs:** AIC-03, AIC-04, REP-04 (AICC arm).

- [ ] CMI groups over HACP with suspend/resume persistence; validation patterns encoded from the targeted CMI001 revision — never over-strict (conformant timespans must not be flagged) (AIC-03).
- [ ] AICC rule set: command ordering, session id validity, version handling, data formats, status transitions, mandatory elements (AIC-04) — per-rule fixtures.
- [ ] Report + UI light-up for AICC; REP-04 schema check re-run across all four specs.
- [ ] Full-product regression: entire fixture corpus, all specs, all OSes → tag `v0.3.0` after human sign-off.

**Exit:** AICC fixtures green; whole-corpus regression green; report schema unchanged.

---

## 5. Human checkpoints (Anto)

The agent stops and requests these; they are not automatable:

1. **Visual reviews** — Sprint 3 (tree+stage), Sprint 5 (CMI browser), Sprint 7 (HTML report readability).
2. **Multi-OS manual smoke** — Sprints 8, 14, 16, with real-world packages.
3. **Real-world package corpus** — continuously: test vendor/authoring-tool output locally. Real packages are **never committed** (licensing); only hand-rolled fixtures live in the repo. Keep a gitignored `fixtures-local/`.
4. **Spec-ambiguity arbitration** — whenever the escalation rule fires.
5. **Release acts** — publishing, signing keys/notarization, GitHub settings (branch protection, Actions runners).

## 6. Risks and contingencies

| Risk | Mitigation |
|---|---|
| `scorm-again` cross-frame proxy vs sandboxed iframe + custom scheme | Sprint-4 SPIKE before dependent tasks; if sandbox flags must be relaxed, escalate — do not silently weaken LCH-02 |
| Custom-scheme behaviour differs per OS webview | Sprint-3 SPIKE on all three OSes; decisions logged |
| E2E testing maturity (tauri-driver) | Primary test seam = Rust store + self-test SCO harness + JS unit tests; webdriver e2e is additive, not load-bearing |
| LRS conformance breadth underestimated | Sprint 9 isolates plumbing from semantics; reuse ADL test corpora as fixtures where licensing permits, else derive own |
| Linux CI webview dependencies | Documented in Sprint 0; CI matrix from day one so breakage is immediate, not at release |
| Fixture licensing | Hand-rolled fixtures only in-repo; real content stays local (checkpoint 3) |
| Scope drift | The FSD's anti-requirements and CLAUDE.md guardrails bind every sprint; no authoring, no LMS features, no hosting, no Phase-1 sequencing engine |

## 7. FR coverage map

| Sprint | FRs |
|---|---|
| 0 | APP-01 (start), APP-02 (P1) |
| 1 | ING-01/02/03(SCORM)/05, VAL-07, SES-03 (part) |
| 2 | VAL-01/02/03, VAL-07 (acceptance) |
| 3 | LCH-01/02/03, UI-01, UI-05 |
| 4 | S12-01/02, S20-01/02, SES-01/02/03 (zip), UI-02 (basic) |
| 5 | S12-03/05, S20-03/05, SES-05, LCH-04/05, UI-03 |
| 6 | CNF-01..05, S12-04, S20-04/06, UI-04 |
| 7 | REP-01/02/03, S20-07/08, SES-04, UI-02 (full)/06/07, ING-07 (stretch) |
| 8 | APP-01 (complete), APP-03/04, NFR gate, release v1.0.0 |
| 9 | APP-02 (CORS), LRS-06/07/09 |
| 10 | LRS-01/02/03 |
| 11 | LRS-04/05/08 |
| 12 | ING-03 (xAPI), VAL-05, XAP-01/02/03, UI-03 (xAPI) |
| 13 | ING-03 (cmi5), ING-04, VAL-04, CM5-01/02 |
| 14 | CM5-03/04/05, REP-04, release v0.2.0 |
| 15 | ING-03 (AICC), ING-06, VAL-06, AIC-01/02, SES-03 (dirs) |
| 16 | AIC-03/04, REP-04 (AICC), release v0.3.0 |

Every Phase's Must FRs must appear above; if an FSD change adds an FR, add it to a sprint in the same PR.
