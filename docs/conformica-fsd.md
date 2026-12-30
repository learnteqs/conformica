# Conformica — Functional Specification Document (FSD)

| | |
|---|---|
| **Project** | Conformica — local-first conformance lab for e-learning content |
| **Document** | Functional Specification, full product (Phases 1–3) |
| **Status** | Draft for review |
| **Version** | 0.1 |
| **Date** | 2026-06-07 |
| **License** | MIT (project); document CC-BY-4.0 |
| **Companion docs** | `docs/conformica-pitch.md` (vision), `docs/conformica-architecture-phase1.md` (architecture) |

---

## 1. Introduction

### 1.1 Purpose

This document specifies *what Conformica does*: the functional behaviour of the full product across all three delivery phases, expressed as numbered, testable requirements. It is the reference for contributors implementing features, for reviewers judging whether a change is in scope, and for testers deriving test cases.

It deliberately does not restate the architecture (see the architecture doc) or the e-learning specifications themselves; where a requirement depends on spec behaviour it cites the governing spec, which remains authoritative.

### 1.2 Product summary

Conformica is a cross-platform desktop application that loads an e-learning package (SCORM 1.2, SCORM 2004, xAPI, cmi5, or AICC), runs it against an embedded, local, spec-faithful LMS surface, shows every message between content and LMS live, validates package and runtime behaviour against the governing spec, and exports a conformance report. Everything runs on the user's machine; nothing is uploaded.

### 1.3 Audience

Contributors and maintainers; testers writing conformance fixtures; technically literate users evaluating whether Conformica fits their workflow.

### 1.4 Requirement conventions

- Requirements are numbered `FR-<AREA>-<nn>` (functional) and `NFR-<nn>` (non-functional).
- Each requirement carries a **Phase** (1, 2, 3 — per the roadmap) and a **Priority** within that phase: **Must** (phase cannot ship without it), **Should** (expected, may slip a minor release), **Could** (valuable, unscheduled).
- "Spec" in any SCORM requirement means the ADL SCORM 1.2 RTE/CAM or SCORM 2004 (3rd/4th Ed.) RTE/CAM/SN books as applicable; in xAPI requirements the xAPI Specification 1.0.3; in cmi5 requirements the cmi5 Specification (current edition); in AICC requirements the AICC CMI001 guidelines (HACP).
- Acceptance criteria are written to be automatable wherever possible, in line with the project's working style: a requirement is done when its tests pass against real fixtures, not when it "looks right".

### 1.5 References

| Ref | Document |
|---|---|
| [PITCH] | `docs/conformica-pitch.md` |
| [ARCH] | `docs/conformica-architecture-phase1.md` |
| [SCORM12] | ADL SCORM Version 1.2 (RTE and CAM books) |
| [SCORM2004] | ADL SCORM 2004 3rd/4th Edition (CAM, RTE, SN books) |
| [XAPI] | xAPI Specification v1.0.3 (ADL) |
| [CMI5] | cmi5 Specification, current edition (ADL) |
| [AICC] | AICC CMI001 — CMI Guidelines for Interoperability (HACP binding) |
| [XML] | W3C Extensible Markup Language (XML) 1.0, Fifth Edition |

### 1.6 Glossary

| Term | Meaning |
|---|---|
| **SCO** | Shareable Content Object — a launchable SCORM unit that communicates with the LMS API |
| **Asset** | SCORM resource launched without API communication |
| **AU** | Assignable Unit — the launchable unit in cmi5 and AICC |
| **CMI data model** | The `cmi.*` tree of runtime data elements defined by SCORM/AICC |
| **LRS** | Learning Record Store — the xAPI statement endpoint |
| **HACP** | HTTP AICC Communication Protocol — form-encoded HTTP binding for AICC CMI |
| **Manifest** | Package descriptor: `imsmanifest.xml` (SCORM), `cmi5.xml` (cmi5), `tincan.xml` (xAPI), `.crs/.des/.au/.cst` files (AICC) |
| **Session** | One launch-to-termination run of one SCO/AU inside Conformica |
| **Registration** | cmi5 term: one enrolment of one learner in one course, spanning sessions |
| **Finding** | One validation/conformance observation (error, warning, or info) produced by the rule engine |
| **Verdict** | The aggregate conformance judgement for a package or session |

---

## 2. Product overview

### 2.1 Users

1. **Content developers** building courses (authoring-tool output or hand-rolled) who need to debug LMS communication and certify conformance before delivery.
2. **Instructional designers / training teams** receiving vendor content who need to verify it before loading it into a production LMS — often in regulated industries where content must not be uploaded to third-party services.
3. **LMS vendors and QA engineers** reproducing customer issues and testing edge-case packages.
4. **Standards implementers** studying how real content behaves against the spec.

### 2.2 Product principles (binding on all requirements)

1. **Local-first.** No content, learner data, or telemetry leaves the machine. The app is fully functional offline.
2. **Never lie about conformance.** A verdict states only what was actually validated; anything unexercised is reported as untested, not as passing. False "conformant" is the worst failure the product can have.
3. **Spec-faithful, spec-cited.** Every finding traces to a rule, and every rule traces to a clause of the governing spec.
4. **Inspector, not LMS.** Conformica provides the minimum LMS surface needed to exercise content. It does not manage learners, curricula, or completion records beyond the session at hand.
5. **One pipeline, many transports.** All specs converge on the same session-event store, the same inspector views, and the same report format. A new spec is a new transport plus a new rule set — not a new app.

### 2.3 Explicitly out of scope (anti-requirements)

- Authoring or editing content packages — not offered, not even "no-op repackaging for testing".
- Multi-user/LMS features: user accounts, enrolment management, persistent gradebooks, scheduling.
- Hosted/cloud operation of any kind; no server deployment mode.
- Certifying content "ADL certified" — Conformica reports conformance findings; formal certification programs remain with their owners.

---

## 3. System context (summary)

Binding architectural decisions are in [ARCH]; functional requirements below assume them:

- Tauri desktop app, single Rust process; React/TypeScript inspector UI in the webview.
- Rust owns canonical session state and all conformance verdicts; the UI is a view.
- The inspector UI talks to Rust over Tauri IPC, always. Content talks to Rust by whatever its spec dictates: SCORM via a JS API object in the window tree (provided by `scorm-again`, forwarded to Rust over IPC); xAPI/cmi5/AICC via HTTP to an in-process axum server on `127.0.0.1`.
- Package files are served to a sandboxed content iframe via a Tauri custom URI scheme.

---

## 4. Functional requirements

### 4.1 Package ingestion (ING)

**FR-ING-01 — Load package by drag-and-drop and file picker** (Phase 1, Must)
The user can load a package by dropping a `.zip` onto the app window or choosing it via a native file-open dialog.
*Acceptance:*
- Dropping a valid `.zip` anywhere on the main window begins ingestion; a visible progress state appears within 200 ms.
- The file picker filters to `.zip` (and AICC course-structure file selection per FR-ING-06) but allows "all files".
- Loading a new package while one is open prompts to close the current session.

**FR-ING-02 — Extraction to a managed temporary workspace** (Phase 1, Must)
The app extracts the archive to a per-package temporary directory it owns, and cleans it up.
*Acceptance:*
- Extraction handles nested directories, UTF-8 names, and files up to at least 2 GB total.
- Zip-slip path traversal entries (`../`) are rejected with a fatal ingestion error naming the offending entry.
- Temp directories are removed on package close and on app exit; orphans from a crashed run are swept on next start.

**FR-ING-03 — Format detection** (Phase 1: SCORM; Phase 2: xAPI/cmi5; Phase 3: AICC; Must)
The app detects the package format from its descriptor files: `cmi5.xml` → cmi5; `tincan.xml` → xAPI; `imsmanifest.xml` → SCORM/IMS CP (version from `schemaversion`/namespaces); AICC structure files (`.crs`, `.des`, `.au`, `.cst`) → AICC.
*Acceptance:*
- Each format is detected from its descriptor at the package root; detection result includes spec and version (e.g., SCORM 2004 4th Ed.).
- A package with no recognizable descriptor yields a clear "format not recognized" finding listing what was looked for, not a crash or silent SCORM assumption.
- Detection of a not-yet-implemented format (e.g., AICC before Phase 3) is reported as "recognized, not yet supported".

**FR-ING-04 — Multi-descriptor packages prompt the user** (Phase 2, Must)
When a package contains more than one valid descriptor (e.g., `cmi5.xml` plus a compatibility `imsmanifest.xml`), the user chooses which spec to test against; the choice is recorded in the session and report.
*Acceptance:*
- A dual cmi5+SCORM package produces a mode prompt listing each detected descriptor; no silent precedence.
- The selected mode is shown in the inspector header and embedded in the exported report.

**FR-ING-05 — Ingestion error reporting** (Phase 1, Must)
Corrupt archives, encrypted zips, missing descriptors, and unreadable files produce user-readable errors that identify the file and reason, surfaced in the same findings panel as validation results.
*Acceptance:*
- A truncated zip, a password-protected zip, and a zip with an unreadable entry each produce a distinct, named error finding; the app remains usable.

**FR-ING-06 — AICC non-zip ingestion** (Phase 3, Should)
AICC courses commonly ship as loose structure files; the user can select a folder or the `.crs` file directly.
*Acceptance:*
- Selecting a directory containing valid `.crs/.des/.au/.cst` files ingests it identically to a zipped equivalent.

**FR-ING-07 — Recent packages** (Phase 1, Could)
The app lists recently loaded packages (path, format, last verdict) for one-click reload. Paths only; package content is never copied outside the temp workspace.
*Acceptance:*
- Reopening a moved/deleted package shows a non-fatal "file no longer exists" notice.

### 4.2 Static validation (VAL)

Static validation runs at ingestion, before launch, and produces findings (error / warning / info) in the conformance panel and report.

**FR-VAL-01 — SCORM manifest parse and structural validation** (Phase 1, Must)
`imsmanifest.xml` is parsed into organizations → items → resources with launch URLs, and validated structurally: well-formed XML, required elements/attributes, `schemaversion` consistency, identifier uniqueness and referential integrity (`identifierref` resolves), resource `href` presence for launchable items.
*Acceptance:*
- A valid 1.2 and a valid 2004 manifest each yield a complete tree (organizations, items, SCO/Asset typing via `adlcp:scormtype`/`scormType`, launch URLs built from resource `href` plus `xml:base` plus item `parameters`).
- Malformed XML, missing `<organizations>`, dangling `identifierref`, and missing referenced files each produce a distinct finding with severity error, citing [SCORM12]/[SCORM2004] CAM.
- Findings never abort parsing prematurely: the parser reports all detectable issues in one pass, not just the first.
- A manifest in UTF-16 (either byte order) yields the same tree and findings as the same manifest in UTF-8, since [XML] §4.3.3 requires parsers to read both; an encoding declaration that contradicts the bytes is a distinct error citing [XML] §4.3.3, and the manifest is still checked as read.

**FR-VAL-02 — SCORM file-inventory check** (Phase 1, Must)
Every `<file href>` and every resource `href` referenced by the manifest is checked against the extracted package; missing files are errors, files present but unreferenced are info-level findings.
*Acceptance:*
- A package whose SCO references `lesson.js` absent from the zip produces an error naming both the resource and the missing path.

**FR-VAL-03 — SCORM 2004 sequencing information parse** (Phase 1, Must — parse/display; validation Should)
`imsss:sequencing` elements (control modes, rules, limit conditions, objectives, rollup) are parsed and shown on the manifest tree; structural errors in sequencing XML are findings.
*Acceptance:*
- A manifest with sequencing rules shows them attached to the right items in the tree.
- Note: *executing* full IMS Simple Sequencing is governed by FR-S20-08 and is explicitly limited; parsing is not.

**FR-VAL-04 — cmi5 course structure validation** (Phase 2, Must)
`cmi5.xml` is parsed (course → blocks → AUs) and validated against the cmi5 course-structure schema: required ids (course id, AU ids as valid IRIs), `launchMethod`, `moveOn`, `masteryScore` range (0..1 decimal), `launchParameters`, referenced AU files present (for zip-contained AUs).
*Acceptance:*
- Each schema violation produces a finding citing [CMI5] course-structure section; AU ids that are not valid IRIs are errors.

**FR-VAL-05 — xAPI `tincan.xml` validation** (Phase 2, Should)
For xAPI bundles, `tincan.xml` activities are parsed for launch URL and activity id; structural problems are findings. (The file is a de facto convention, not a formal spec — findings cite it as such and are warnings at most, except an unusable launch URL, which is an error.)
*Acceptance:*
- A bundle with no launchable activity yields an error explaining nothing can be launched.

**FR-VAL-06 — AICC course-structure validation** (Phase 3, Must)
`.crs/.des/.au/.cst` (and optional `.ort/.pre/.cmp`) files are parsed and cross-validated: consistent course id, every AU in `.des`/`.cst` defined in `.au`, level counts matching declared totals, file references resolvable.
*Acceptance:*
- Removing an AU row from `.au` while it remains in `.cst` produces a cross-reference error finding.

**FR-VAL-07 — Validation findings are first-class** (Phase 1, Must)
Every static finding has: stable rule id, severity, human message, file/line (where derivable), and spec citation. Findings appear identically in the UI panel and the exported report.
*Acceptance:*
- The same package validated twice produces byte-identical findings lists (stable ordering, stable ids).

### 4.3 Content serving and launch (LCH)

**FR-LCH-01 — Serve extracted content over a custom URI scheme** (Phase 1, Must)
Extracted package files are served to the webview through a Tauri custom-scheme protocol handler with correct MIME types; no general filesystem exposure.
*Acceptance:*
- Only files under the active package's temp dir are servable; path-escape requests return 404-equivalent.
- HTML, JS, CSS, JSON, XML, images, audio, video, and fonts load with correct `Content-Type`; SCO content with relative asset paths renders.
- A SCO can read its own package's files with `fetch` and `XMLHttpRequest`; such requests reach nothing else (FR-APP-03).

**FR-LCH-02 — Isolated content iframe** (Phase 1, Must)
Content runs in an `<iframe>` inside the inspector UI with scripts enabled and both top-navigation and Tauri IPC access denied. To preserve synchronous SCORM-API fidelity — the API contract is synchronous, and `scorm-again`'s cross-frame proxy returns *optimistic* values synchronously (validating only later, over async `postMessage`), which would make the LMS-side error-code checks lie (see `docs/decisions.md`) — the iframe is **same-origin**, and the SCO discovers and calls the real `Scorm12API`/`API_1484_11` object directly in the parent frame. The isolation boundary is therefore enforced by **Tauri v2 capabilities + a strict Content-Security-Policy** (denying the content window the `invoke` bridge and top-level navigation), not by the iframe `sandbox` attribute.
*Acceptance:*
- Content cannot call Tauri `invoke`, navigate the top window, or read inspector DOM (verified by a hostile test fixture, on all three OSes).
- A SCO locating its API via the standard parent/opener walk finds it and completes a full Initialize→Terminate session, with each call answered synchronously and carrying the spec-correct return value and error code.

**FR-LCH-03 — Launchable-unit selection** (Phase 1, Must)
The user launches any launchable unit (SCO/Asset, AU) from the manifest tree; default launch is the first launchable item of the default organization (SCORM), the first AU (cmi5/AICC), or the declared launch activity (xAPI).
*Acceptance:*
- Items without resources (container items) are visibly non-launchable.
- Launch parameters from the manifest (item `parameters`, cmi5 `launchParameters`, AICC launch line) are appended/passed per spec.

**FR-LCH-04 — Session lifecycle controls** (Phase 1, Must)
The user can launch, terminate (graceful), force-kill (simulating browser close), and relaunch a unit; each launch is a new session in the store. cmi5 adds new-registration control (FR-CM5-02).
*Acceptance:*
- Force-kill produces a session marked abnormal-termination, and (SCORM) a finding if the content never called Terminate/LMSFinish.
- Terminate and Reset close the unit and record its last calls, then the same finding applies at once.
- If the unit asks "Leave this page?" as it is closed, Conformica waits for the answer. If the user stays, the unit keeps running and the action that would have closed it doesn't happen.
- Relaunch after a suspend (`cmi.exit=suspend` / cmi5 resume) restores state per the governing spec, and the report records the resume.

**FR-LCH-05 — Learner identity configuration** (Phase 1, Must)
The user can set the simulated learner (id, name; xAPI: account/mbox forms) before launch; defaults are provided. The identity feeds `cmi.core.student_id`/`cmi.learner_id`, the xAPI actor, cmi5 actor, and AICC student fields.
*Acceptance:*
- Changing identity between sessions is reflected in the next session's data and statements; changing it mid-session is not allowed.

### 4.4 Session and event model (SES)

The session-event store is the product's spine: every transport feeds it, every view reads it.

**FR-SES-01 — Canonical session store in Rust** (Phase 1, Must)
All runtime events (API calls, HTTP requests, statements, lifecycle events) are appended to an ordered, timestamped, per-session event log owned by Rust. The UI and the report are derived from this log; neither holds independent state.
*Acceptance:*
- Every event carries: monotonic sequence number, wall-clock timestamp, transport (IPC/HTTP), session id, event kind, full payload, and the rule findings it triggered.
- Killing and reopening the inspector view (webview reload) reconstructs the identical log from Rust.

**FR-SES-02 — Live event streaming to the UI** (Phase 1, Must)
New events are pushed to the inspector within 150 ms of capture, over Tauri events, regardless of originating transport (IPC in Phase 1; axum→broadcast→emit from Phase 2 [ARCH]).
*Acceptance:*
- A SCO issuing 100 `SetValue` calls in a burst renders all 100 in order without UI freeze (batching permitted, ordering preserved).

**FR-SES-03 — Session metadata and integrity** (Phase 1, Must)
A session records: package identity (name, SHA-256 of the zip; for directory ingestion per FR-ING-06 — Phase 3 — the SHA-256 of a canonical digest of sorted relative paths + file contents), format/version, launched unit, learner identity, app version, start/end, termination kind (normal / abnormal / never-terminated).
*Acceptance:*
- The exported report reproduces all session metadata; for zip packages the hash matches an independent `sha256sum` of the source zip. *(The Phase-1 Must covers zip hashing; deterministic cross-platform directory hashing ships with FR-ING-06 in Phase 3.)*

**FR-SES-04 — Multi-session history per package** (Phase 1, Should)
Sessions accumulate while a package is open; the user can browse previous sessions' logs and findings and include any subset in the export.
*Acceptance:*
- After three launches, all three sessions are listed with verdicts; selecting an old one shows its full log read-only.

**FR-SES-05 — Cross-session persistence of runtime state** (Phase 1, Must)
LMS-side persisted state (SCORM CMI after `cmi.exit=suspend`; cmi5/xAPI State documents; AICC core after suspend) survives across sessions within the open package, so resume behaviour can be tested; the user can reset it ("fresh attempt") at any time.
*Acceptance:*
- SCORM: suspend then relaunch yields `cmi.entry="resume"` and restored `suspend_data`; reset yields `entry="ab-initio"` and empty data model.
- Reset is recorded as an explicit event in the log.

### 4.5 SCORM 1.2 runtime (S12)

Runtime provision is by `scorm-again`'s `Scorm12API` instantiated in the parent frame with no commit URL [ARCH]; Conformica's job is capture, validation, and verdicts. Conformance rules cite [SCORM12] RTE.

**FR-S12-01 — API object discovery** (Phase 1, Must)
An `API` object exposing the eight LMS functions (`LMSInitialize`, `LMSFinish`, `LMSGetValue`, `LMSSetValue`, `LMSCommit`, `LMSGetLastError`, `LMSGetErrorString`, `LMSGetDiagnostic`) is discoverable from the content iframe via the spec's parent/opener search.
*Acceptance:*
- Reference SCOs (ADL examples and major authoring-tool output) find the API and complete a session.

**FR-S12-02 — Full call capture** (Phase 1, Must)
Every API call is captured with function name, arguments, return value, resulting error code, and timestamp — including calls made in an invalid state (before initialize, after finish), which must be captured *and* answered with the spec-correct error rather than swallowed.
*Acceptance:*
- `LMSGetValue` before `LMSInitialize` returns `""`, sets error 301, and appears in the log flagged as a content conformance finding.

**FR-S12-03 — CMI data model implementation** (Phase 1, Must)
The full 1.2 CMI data model is honoured: mandatory groups (`cmi.core.*`, `cmi.suspend_data`, `cmi.launch_data`) and optional groups (`cmi.comments`, `cmi.comments_from_lms`, `cmi.objectives.n.*`, `cmi.student_data.*`, `cmi.student_preference.*`, `cmi.interactions.n.*`) with spec-correct read/write permissions, vocabularies, formats, and SPM limits (e.g., `suspend_data` 4096 chars).
*Acceptance:*
- Writing a read-only element returns `false` with error 403; reading a write-only element (e.g., `cmi.interactions.n.result`) sets error 404; type/vocabulary violations set 405; keyword misuse (`_children`/`_count` writes) sets 402.
- `cmi.core.session_time` accepts CMITimespan (`HHHH:MM:SS.SS`) and accumulates into `cmi.core.total_time` across sessions.

**FR-S12-04 — SCORM 1.2 runtime conformance rules** (Phase 1, Must)
A rule set evaluates content behaviour, including at minimum: initialize-before-use; single successful initialize per session; no API use after `LMSFinish`; `LMSFinish` called before unload (else abnormal-termination finding); `lesson_status` vocabulary use; `exit`/`entry` consistency for suspend/resume; SPM overruns; mastery-score interaction (`cmi.student_data.mastery_score` vs status changes) as informational analysis.
*Acceptance:*
- Each rule has a stable id, severity, spec citation, and at least one passing and one failing fixture package in the test suite.
- A clean reference SCO yields zero error-severity runtime findings.

**FR-S12-05 — LMS-side behaviour fidelity** (Phase 1, Must)
The embedded LMS side itself behaves per spec so that content is tested against truth: correct error-code semantics, `GetErrorString`/`GetDiagnostic` for all defined codes, element defaults and initialization from manifest (`<adlcp:masteryscore>` → `cmi.student_data.mastery_score`, `<adlcp:datafromlms>` → `cmi.launch_data`, learner identity → `cmi.core.student_id/_name`).
*Acceptance:*
- An LMS-side self-test fixture (a SCO that probes defaults, error strings, and read/write matrices) passes 100%.

### 4.6 SCORM 2004 runtime (S20)

Runtime provision by `scorm-again`'s `Scorm2004API` (no commit URL). Target editions: 3rd and 4th. Rules cite [SCORM2004] RTE/SN.

**FR-S20-01 — API object discovery** (Phase 1, Must)
`API_1484_11` exposing `Initialize`, `Terminate`, `GetValue`, `SetValue`, `Commit`, `GetLastError`, `GetErrorString`, `GetDiagnostic` is discoverable per the spec search algorithm.
*Acceptance:* as FR-S12-01 for 2004 reference content.

**FR-S20-02 — Full call capture** (Phase 1, Must)
As FR-S12-02, with 2004 error-code semantics (e.g., 122 retrieve-before-init, 132 store-before-init, 112/113 termination state errors, 123/133 after-termination errors).
*Acceptance:*
- `GetValue` before `Initialize` returns `""` with error 122 and is logged as a finding; `Terminate` before `Initialize` yields 112.

**FR-S20-03 — CMI data model implementation** (Phase 1, Must)
The full 2004 data model: `cmi.completion_status`, `cmi.success_status`, `cmi.score.scaled` (validated −1..1), `cmi.progress_measure`, `cmi.location`, `cmi.exit`, ISO-8601 `cmi.session_time`/`total_time`, `cmi.suspend_data` (SPM 64,000 chars), read/write `cmi.interactions.n.*` (typed, with `learner_response` format per interaction type), `cmi.objectives.n.*` (incl. unique ids), `cmi.comments_from_learner/_lms`, `cmi.learner_preference.*`, plus `adl.nav.request` and `adl.nav.request_valid.*`.
*Acceptance:*
- Violations return the spec-defined **2004** error codes — which differ from 1.2's and must *not* be reused from FR-S12-03: `404` = set on a read-only element, `405` = get on a write-only element, `406` = type/format mismatch, `407` = value out of range, `408` = dependency not established; `403` = *value not initialized* (not 1.2's "read-only"), `402` = unimplemented element (2004 has no keyword-write `402`), `401` = undefined element; `301`/`351`/`391` = general get/set/commit failure with `GetDiagnostic` populated.
- `cmi.score.scaled = "2"` is rejected with `407` (out of range) and a finding; a set on a read-only element (e.g. `cmi.completion_threshold`) returns `false` with `404` — a fixture asserts this 1.2→2004 shift.

**FR-S20-04 — SCORM 2004 runtime conformance rules** (Phase 1, Must)
Rule set including at minimum: lifecycle legality (single Initialize, Terminate exactly once, no calls after Terminate); `credit`/`mode` consistency; completion vs success status reasoning (informational); `suspend_data` SPM; interactions correctness (type vs `learner_response` pattern, `result` vocabulary); objective id uniqueness; navigation requests only from legal states.
*Acceptance:* as FR-S12-04 (fixtures per rule; clean reference SCO ⇒ zero error findings).

**FR-S20-05 — LMS-side behaviour fidelity** (Phase 1, Must)
2004 mirror of FR-S12-05: spec-correct defaults, error strings, manifest-fed initialization: `adlcp:dataFromLMS` → `cmi.launch_data`; `adlcp:completionThreshold` → `cmi.completion_threshold`; and `imsss:minNormalizedMeasure` → `cmi.scaled_passing_score` *only when* `imsss:satisfiedByMeasure="true"`. Reading these manifest values to initialize the data model is in scope even though *executing* the Simple Sequencing around them is not (FR-S20-08).
*Acceptance:* LMS-side self-test SCO passes 100%.

**FR-S20-06 — Navigation request capture** (Phase 1, Must)
`adl.nav.request` writes and the implicit exit-triggered navigation are captured and shown; `adl.nav.request_valid.*` reads answer truthfully for the implemented navigation model.
*Acceptance:*
- A SCO setting `adl.nav.request = "continue"` then terminating produces a logged navigation event.

**FR-S20-07 — Multi-SCO flow navigation** (Phase 1, Should)
For multi-SCO packages, Conformica honours `continue`/`previous`/`choice` requests by launching the corresponding SCO in tree order, so multi-SCO courses are walkable end-to-end.
*Acceptance:*
- A 3-SCO linear course can be completed SCO-to-SCO via continue requests, producing three sessions under one package run.

**FR-S20-08 — Sequencing engine boundary (honesty requirement)** (Phase 1, Must)
Full IMS Simple Sequencing execution (rollup, limit conditions, rule evaluation) is **not** implemented in Phase 1. Conformica must say so: when a package declares sequencing whose behaviour Conformica does not execute, the report carries an explicit "sequencing declared but not exercised — navigation tested in flow-only mode" notice, and no sequencing-dependent verdict is emitted.
*Acceptance:*
- A sequencing-heavy package's report contains the notice verbatim in the coverage section; no rule claims sequencing conformance either way.
- (Forward note: a sequencing engine is a candidate post-Phase-1 enhancement; this FSD intentionally does not commit it.)

### 4.7 Embedded xAPI LRS (LRS)

Phase 2 stands up a minimal but conformant LRS inside the axum server, used by both plain-xAPI and cmi5 testing. Baseline spec: [XAPI] 1.0.3 (xAPI 2.0 is an open question, §7). All endpoints live under `http://127.0.0.1:<ephemeral>/xapi/`.

**FR-LRS-01 — Statement resource** (Phase 2, Must)
`PUT`/`POST`/`GET` (and `HEAD`) on `/statements` per spec: `PUT` with `statementId`, `POST` single or batch, `GET` by `statementId`/`voidedStatementId` or filtered (`agent`, `verb`, `activity`, `registration`, `since`, `until`, `limit`, `ascending`, `related_activities`, `related_agents`, `format` ids/exact/canonical) with `more` paging.
*Acceptance:*
- Statement ids: client-supplied UUIDs honoured, duplicates with differing content rejected (409), true duplicates idempted; server assigns UUIDs otherwise.
- Filtered `GET` results match an independent reference implementation's results on a shared fixture set.

**FR-LRS-02 — Statement validation and immutability** (Phase 2, Must)
Incoming statements are validated structurally before acceptance: required `actor`/`verb`/`object`; the full Actor model — every Agent and every Identified Group carries exactly one inverse functional identifier (IFI), while an Anonymous Group carries no IFI and a non-empty `member` list of Agents (each with one IFI); verb/activity ids are IRIs; `timestamp`/`stored` ISO 8601; `result.score.scaled` −1..1; context rules (e.g., `revision`/`platform` only for activity objects); SubStatement constraints. Accepted statements are immutable; rejected ones return 400 with a reason — and the rejection itself is captured as a session event and finding.
*Acceptance:*
- The ADL/LRS-test malformed-statement corpus (or equivalent fixture set) is rejected item-for-item; valid corpus accepted item-for-item.

**FR-LRS-03 — Voiding** (Phase 2, Must)
`voided` verb processing per spec: voiding statements reference a target by id, voided statements are excluded from normal `GET` but retrievable via `voidedStatementId`; voiding a voiding statement has no effect.
*Acceptance:* spec-derived fixture sequence passes.

**FR-LRS-04 — Document resources** (Phase 2, Must)
State API (`/activities/state`), Activity Profile (`/activities/profile`), Agent Profile (`/agents/profile`): `PUT`/`POST`/`GET`/`DELETE` with multi-document listing (`since`), JSON merge semantics for `POST`, and concurrency control per spec — every document `GET` (State, Activity Profile, Agent Profile) returns an `ETag`, and the LRS honours `If-Match`/`If-None-Match` on all three; the *client* obligation to send those preconditions is required on Profile writes (State writes may omit them).
*Acceptance:*
- Conditional-request matrix (matching/stale/absent ETags) behaves per spec, verified by fixtures; State documents are partitioned by activity, agent, and registration.

**FR-LRS-05 — Ancillary resources** (Phase 2, Must)
`/about` returns supported version(s); `/activities` and `/agents` return the canonical activity object and expanded Person object respectively.
*Acceptance:* each endpoint matches spec response shape on fixtures.

**FR-LRS-06 — Versioning and headers** (Phase 2, Must)
`X-Experience-API-Version` is required on all requests (except `/about`), echoed on responses; `1.0.x` accepted. Missing/unsupported versions are 400 — and logged as content findings.
*Acceptance:* requests at `1.0.0`–`1.0.3` accepted; `0.9`, `1.1.0`, and absent header rejected with explanatory body.

**FR-LRS-07 — Authentication** (Phase 2, Must)
HTTP Basic auth with per-package generated credentials (shown in the inspector); requests with missing/wrong credentials get 401 and a finding. No OAuth in baseline.
*Acceptance:* credentials are regenerated per package load and never persisted outside the session store.

**FR-LRS-08 — Attachments** (Phase 2, Should)
`multipart/mixed` statement attachments per spec (signature attachments validated as Could): storage, `attachments=true` retrieval, hash verification.
*Acceptance:* attachment round-trip preserves bytes and `sha2` matches; mismatched hash is rejected with 400.

**FR-LRS-09 — Full HTTP traffic capture** (Phase 2, Must)
Every LRS request/response (method, path, headers, body, status, duration) becomes a session event, linked to the statements/documents it carried, and to any findings.
*Acceptance:* the inspector shows the raw HTTP exchange for any statement in ≤ 2 clicks from the statement view.

### 4.8 xAPI package testing (XAP)

**FR-XAP-01 — xAPI bundle launch** (Phase 2, Must)
For `tincan.xml` bundles, the launch activity opens in the content iframe with the conventional query parameters (`endpoint`, `auth`, `actor`, `activity_id`, `registration`) pointing at the embedded LRS.
*Acceptance:* a reference Tin Can–style course launches, issues statements, and they appear live.

**FR-XAP-02 — xAPI runtime conformance rules** (Phase 2, Must)
Beyond per-statement validation (FR-LRS-02), session-level rules: statement ordering sanity (timestamps vs received order, informational), registration consistency across the session, actor consistency with the configured learner, verb IRI resolvability *format* (not network resolution), duplicate-id detection.
*Acceptance:* rule fixtures as per FR-S12-04 pattern.

**FR-XAP-03 — Ad-hoc LRS mode** (Phase 2, Should)
The embedded LRS is usable without a package: the user opens an "LRS endpoint" panel showing URL+credentials, points any external xAPI client at it, and watches statements live. (Still local-only; the server binds loopback exclusively.)
*Acceptance:* a curl-issued statement from the same machine appears in the inspector with full validation.

### 4.9 cmi5 (CM5)

cmi5 = the embedded LRS + a launch orchestrator + the cmi5 statement/session rule set. Rules cite [CMI5].

**FR-CM5-01 — cmi5 launch sequence** (Phase 2, Must)
For a chosen AU, Conformica performs the LMS half of the cmi5 launch: writes the `LMS.LaunchData` State document (launch mode, launch parameters, masteryScore, moveOn, returnURL, contextTemplate); constructs the launch URL with `endpoint`, `fetch`, `actor`, `registration`, `activityId`; serves a one-time `fetch` URL that returns the auth token exactly once.
*Acceptance:*
- A conformant AU completes launch→`Initialized`→…→`Terminated` against the orchestrator.
- A second `fetch` call returns the spec error response and raises a content finding (token re-fetch).

**FR-CM5-02 — Registration management** (Phase 2, Must)
The user can start a new registration or continue an existing one per learner+course; registration scopes State documents and statement context per spec.
*Acceptance:* two registrations of the same AU keep separate `LMS.LaunchData` and statement streams.

**FR-CM5-03 — cmi5 defined-statement rules** (Phase 2, Must)
The rule engine validates the AU's nine cmi5-defined statements. Verbs and cardinalities: `launched`, `satisfied`, `abandoned`, and `waived` are LMS-side and emitted by Conformica (`abandoned` on abnormal session termination — see force-kill, FR-LCH-04; `waived` carries a waived reason and counts toward `moveOn`); the AU emits `initialized` first and `terminated` last, exactly one of each per session, at most one `completed` and at most one `passed` per registration, and no `failed` after a `passed` within a registration. Required context: session id extension, the cmi5 category activity `https://w3id.org/xapi/cmi5/context/categories/cmi5` on defined statements, registration present. `masteryScore` vs `score.scaled` consistency is guarded and bidirectional: when `masteryScore` is present in `LMS.LaunchData` *and* `score.scaled` is present, a `passed` requires `scaled ≥ masteryScore` and a `failed` requires `scaled < masteryScore` — otherwise no finding. `moveOn` satisfaction is evaluated across the registration (`completed`/`passed`/`waived` as the spec assigns), and Conformica emits the LMS-side `satisfied` statements where the spec assigns them to the LMS.
*Acceptance:*
- Per-rule fixtures: e.g., an AU emitting `passed` with `score.scaled` below `masteryScore` (and, symmetrically, `failed` with `score.scaled` at or above it) produces the corresponding error finding; a score-less `passed`/`failed` does not; a compliant AU produces none.
- cmi5-*allowed* (non-defined) statements are accepted, displayed, and exempted from defined-statement rules.

**FR-CM5-04 — Launch modes** (Phase 2, Should)
The user can launch an AU in `Normal`, `Browse`, or `Review` mode; mode-dependent rules apply (e.g., no `completed`/`passed`/`failed` defined statements outside Normal).
*Acceptance:* an AU emitting `passed` in Browse mode triggers the spec-cited finding.

**FR-CM5-05 — Course-level progression view** (Phase 2, Should)
The inspector shows block/AU `moveOn` satisfaction across the registration (which AUs are satisfied, what the course requires), as data — not as an LMS gradebook.
*Acceptance:* completing the only AU with `moveOn=Completed` shows course satisfied; the `satisfied` statement appears.

### 4.10 AICC HACP (AIC)

Phase 3 adds an HACP listener to the axum server. Rules cite [AICC] (HACP binding; version per content, typically 2.2–4.0).

**FR-AIC-01 — HACP endpoint** (Phase 3, Must)
A loopback HACP endpoint accepts `application/x-www-form-urlencoded` POSTs with `command`, `session_id`, `version`, `aicc_data`; supported commands: `GetParam`, `PutParam`, and `ExitAU` (required), plus the optional `PutComments`, `PutInteractions`, `PutObjectives` (and `GetComments`) where the AU uses them — noting that interactions, objectives, and comments may instead be delivered inside the `aicc_data` block of an ordinary `PutParam`, and both forms are conformant. Responses use the spec's INI-style body (`error=`, `error_text=`, `version=`, `aicc_data=`).
*Acceptance:*
- A reference HACP AU completes GetParam→PutParam→ExitAU; unknown commands return the spec error code and raise a finding.

**FR-AIC-02 — AICC launch** (Phase 3, Must)
AUs launch with `AICC_URL` (the listener) and `AICC_SID` (session id) appended per spec; session ids are unguessable and single-session.
*Acceptance:* the launched AU's first `GetParam` returns core data initialized from the course structure files and configured learner.

**FR-AIC-03 — CMI core data over HACP** (Phase 3, Must)
`GetParam`/`PutParam` carry the AICC CMI groups ([Core], [Core_Lesson], [Core_Vendor], [Student_Data], [Student_Preferences], [Comments], plus interactions/objectives via their Put commands or inside `PutParam`) with spec formats (status vocabulary, CMI timespan and score forms validated against the *targeted* CMI001 revision — the permitted hour-field width and fractional-second handling vary by revision) and persistence across suspend/resume per FR-SES-05.
*Acceptance:* round-trip fixtures for each group; validation patterns are encoded from the targeted CMI001 revision (not assumed), so conformant timespans are never flagged; malformed `aicc_data` blocks produce parse findings naming the offending line.

**FR-AIC-04 — AICC conformance rules** (Phase 3, Must)
Rule set: command ordering (no `PutParam` after `ExitAU`; session id validity), `version` declared and honoured, data-format violations, lesson-status transitions, mandatory-element presence in `PutParam`.
*Acceptance:* per-rule fixtures as in FR-S12-04.

### 4.11 Inspector UI (UI)

One inspector, every spec: panels specialize by format but share layout, store, and interaction grammar.

**FR-UI-01 — Package/manifest tree** (Phase 1, Must)
A structural tree of the loaded package (organizations/items/resources; course/blocks/AUs; activities) with per-node type badges (SCO/Asset/AU), launchability, validation status, and metadata on selection (ids, launch URL, parameters, sequencing/`moveOn` attributes).
*Acceptance:* every static finding is reachable by clicking its node; tree renders 500-item manifests without jank.

**FR-UI-02 — Live call/traffic log** (Phase 1, Must)
A chronological log of all session events with: timestamp, source, name (API function / HTTP method+path / statement verb), summary, status (ok / content-error / violation). Selecting an entry opens full payload detail (arguments and return; raw HTTP; full statement JSON) with pretty-printing and copy.
*Acceptance:*
- Filter by text, severity, event kind, and session; filters compose.
- Log keeps up with bursts (FR-SES-02) and supports ≥ 10,000 events per session without degradation.

**FR-UI-03 — Data-model browser** (Phase 1, Must)
A live view of LMS-side state: SCORM/AICC CMI tree showing current value, write history per element, and read/write permission; xAPI/cmi5 view of State/Profile documents and statement stream grouped by registration. Values update live; changed nodes flash.
*Acceptance:* after `LMSSetValue("cmi.core.score.raw","85")` the browser shows 85 with the originating event linked; element history lists prior values.

**FR-UI-04 — Conformance panel** (Phase 1, Must)
All findings (static + runtime), grouped by severity and area, each showing rule id, message, spec citation, and a jump-link to the triggering event/node. A live verdict summary (per §4.12) heads the panel.
*Acceptance:* zero-findings state is an explicit "no violations observed — see coverage" rather than an empty pane.

**FR-UI-05 — Content stage** (Phase 1, Must)
The content iframe is visible alongside the inspector (resizable split), so the user interacts with the course as a learner while watching traffic. Stage controls: relaunch, terminate, kill, open-in-window (Could), viewport size presets (Could).
*Acceptance:* interacting with the SCO (answering a quiz) produces immediate visible log/data updates side-by-side.

**FR-UI-06 — Session/timeline controls** (Phase 1, Should)
Session switcher (FR-SES-04), learner identity editor (FR-LCH-05), state reset (FR-SES-05), and registration controls (FR-CM5-02) are presented as one session-control surface.
*Acceptance:* every control writes an explicit event into the log (auditability).

**FR-UI-07 — Search and export affordances** (Phase 1, Should)
Global search across log, data model, and findings; any panel's current view is copyable as JSON/text.
*Acceptance:* searching a CMI element name hits both its data-browser node and the calls that touched it.

### 4.12 Conformance rule engine (CNF)

**FR-CNF-01 — Rule engine in Rust, rules as data** (Phase 1, Must)
All verdicts are computed in Rust over the session store [ARCH]. Each rule is a declared unit with: stable id (`<SPEC>-<area>-<nnn>`), title, severity (error/warning/info), spec citation, and evaluation logic; the active rule set is enumerable (the report lists every rule that ran).
*Acceptance:* `--list-rules` (dev command) or equivalent UI surface enumerates all rules with citations; rule ids never change meaning across releases (retired ids are not reused).

**FR-CNF-02 — Severity and verdict model** (Phase 1, Must)
Findings: **error** (spec violation), **warning** (interoperability risk / SHOULD-violation), **info** (observation). Verdicts per scope (package-static, per-session, per-registration): **non-conformant** (≥1 error), **not tested** (no error, but no SCO was launched or a launched one never called `Initialize` successfully), **conformant with warnings**, **conformant**, always qualified by coverage (FR-CNF-03).
*Acceptance:* verdict computation is a pure function of findings+coverage, unit-tested over a truth table.

**FR-CNF-03 — Coverage honesty** (Phase 1, Must)
Every verdict carries a coverage statement: which rule areas ran, which data-model elements/endpoints were exercised by the content, and what was *not* tested (e.g., FR-S20-08 sequencing notice; optional API groups never touched). Conformica never reports a blanket "conformant" without this qualification.
*Acceptance:* a SCO that only calls Initialize/Terminate yields a verdict whose coverage shows untouched data model; report and UI render it.

**FR-CNF-04 — Two-sided attribution** (Phase 1, Must)
Findings attribute fault correctly: *content* findings (the package misbehaved) vs *package* findings (static) vs *environment* notices (Conformica limitation). LMS-side bugs in Conformica must never surface as content findings — when uncertain the rule emits a warning with both-sided wording.
*Acceptance:* fixture review confirms attribution on every shipped rule.

**FR-CNF-05 — Rule set versioning** (Phase 1, Must)
Reports embed the app version and rule-set version; findings are reproducible: same package + same actions + same versions ⇒ same findings.
*Acceptance:* CI replays a recorded session against the engine and diffs findings byte-for-byte.

### 4.13 Reporting and export (REP)

**FR-REP-01 — JSON report export** (Phase 1, Must)
One self-describing JSON document (versioned schema) containing: tool/rule-set versions, package metadata+hash, mode, static findings, included sessions (full event logs optional/by flag), runtime findings, verdicts, coverage.
*Acceptance:* schema is published in-repo; exports validate against it in CI; a third party can recompute the verdict from the report's findings alone.

**FR-REP-02 — HTML report export** (Phase 1, Must)
A single-file, self-contained HTML report (inline CSS, no external requests, no JS required to read) presenting the same content human-readably: verdict banner, coverage, findings with citations, session summaries, optional full log appendix.
*Acceptance:* opens correctly from `file://` offline; contains zero external resource references (lintable).

**FR-REP-03 — Export scope selection** (Phase 1, Should)
The user picks which sessions to include and whether to embed full event logs and CMI/statement dumps (with a note that learner-identity values appear, since the "learner" is simulated).
*Acceptance:* selections are reflected accurately; default is current session + static findings.

**FR-REP-04 — Cross-spec uniformity** (Phases 2–3, Must)
xAPI/cmi5/AICC reports use the same schema and HTML template — spec-specific content lives in designated sections, so downstream tooling parses one format.
*Acceptance:* JSON schema validates reports of all four specs without per-spec schema forks.

### 4.14 Application shell (APP)

**FR-APP-01 — Single-window desktop app** (Phase 1, Must)
One main window (Tauri), native menus with standard items (open, export, quit, about incl. licenses), OS file-association/drag-drop integration. Windows, macOS, Linux.
*Acceptance:* CI builds on all three platforms; webview-driven UI smoke (WebDriver) runs on Windows and Linux, while macOS coverage is build + headless unit/integration suites plus the manual multi-OS smoke checkpoints (Apple ships no official WebDriver for WKWebView).

**FR-APP-02 — Loopback-only HTTP server** (Phases 1–3, Must; not started in the Mac App Store version until Phase 2, see the 2026-12-25 entry in `decisions.md`)
The axum server binds `127.0.0.1` on an ephemeral port, chosen at startup and handed to the webview [ARCH]; it never binds non-loopback interfaces; CORS is configured for the per-platform custom-scheme origin(s) (incl. preflight) from Phase 2 — the custom-scheme origin differs by OS (`scheme://localhost` on macOS/Linux, `https://scheme.localhost` on Windows), so the allow-list must cover each build target's form.
*Acceptance:* the server binds a loopback address only — asserted structurally (the configured bind address is `127.0.0.1`, and the listener is not reachable on the host's LAN address from within the same process), since a true cross-host connection test is environment-dependent in CI; `/health` responds in Phase 1; xAPI preflight (OPTIONS with auth/version headers) succeeds in Phase 2.

**FR-APP-03 — Zero network egress** (Phase 1, Must)
The application makes no outbound network requests: no telemetry, no update phone-home, no CDN assets at runtime. (If an update checker is ever added it must be opt-in and this requirement revised explicitly.)
*Acceptance:* a network-capture test during a full SCORM and a full cmi5 session shows zero egress packets attributable to the app.

**FR-APP-04 — Graceful degradation and diagnostics** (Phase 1, Should)
Internal errors (parser panics, server failure) surface as in-app diagnostics with a copyable detail block; the app does not crash on malformed packages — by policy, any package-induced crash is a release-blocking bug.
*Acceptance:* the fuzz/hostile-package suite runs without process aborts.

---

## 5. Non-functional requirements

**NFR-01 — Privacy/local-first** (Must): All processing on-device; no accounts; no data leaves the machine (see FR-APP-03). Temp extraction is the only on-disk copy beyond user-initiated exports, and is cleaned (FR-ING-02).

**NFR-02 — Offline** (Must): Every feature works with networking disabled (loopback excepted).

**NFR-03 — Cross-platform parity** (Must): Windows 10+, macOS 12+, mainstream Linux (x86_64; Apple Silicon native). No feature is single-platform.

**NFR-04 — Performance** (Must): Cold start ≤ 3 s on reference hardware; 100 MB package ingest+validate ≤ 5 s; UI interactive during ingestion; event path (content→store→UI) ≤ 150 ms p95; 10k-event sessions navigable.

**NFR-05 — Footprint** (Should): Installer ≤ 30 MB excluding webview runtime (Tauri norm); idle RAM ≤ 300 MB.

**NFR-06 — Security** (Must): Untrusted content is the threat model: isolated content iframe with capability/CSP-enforced IPC and navigation denial (FR-LCH-02), zip-slip defense (FR-ING-02), loopback-only server with per-load credentials (FR-LRS-07), no content access to IPC. Content is executed deliberately — users are warned that packages run code, as in any LMS.

**NFR-07 — Testability** (Must): Every conformance *rule* ships with passing+failing fixture packages; the fixture corpus is in-repo and CI-run. (The LMS-side fidelity self-tests — FR-S12-05/S20-05 — are 100%-pass harnesses, not rules, so the passing/failing-pair convention does not apply to them.) Spec-behaviour code paths target full fixture coverage before release (per the project's goal-driven working style).

**NFR-08 — Licensing** (Must): MIT; all runtime dependencies MIT/Apache-2.0/BSD-compatible; license inventory in the About dialog.

**NFR-09 — Accessibility & i18n** (Could): Keyboard-navigable inspector, sensible contrast; English-only UI initially, strings externalized.

**NFR-10 — Maintainability commitments** (Should): Stable rule ids (FR-CNF-01), versioned report schema (FR-REP-01), Conventional Commits, small PRs — per `CONTRIBUTING.md`.

---

## 6. Phase traceability

| Area | Phase 1 (SCORM) | Phase 2 (xAPI+cmi5) | Phase 3 (AICC) |
|---|---|---|---|
| Ingestion | ING-01/02/03/05 (+07 Could) | ING-03 (xAPI/cmi5 arms), ING-04 | ING-03 (AICC arm), ING-06 |
| Static validation | VAL-01/02/03/07 | VAL-04/05 | VAL-06 |
| Launch | LCH-01…05 | (reused) + cmi5 launch CM5-01 | AIC-02 |
| Session/event | SES-01…05 | (reused) | (reused) |
| Runtime — SCORM | S12-01…05, S20-01…08 | — | — |
| LRS | — | LRS-01…09 | — |
| xAPI/cmi5 | — | XAP-01…03, CM5-01…05 | — |
| AICC | — | — | AIC-01…04 |
| Inspector UI | UI-01…07 | format-specific views light up | format-specific views light up |
| Conformance engine | CNF-01…05 | + xAPI/cmi5 rule sets | + AICC rule set |
| Reporting | REP-01/02/03 | REP-04 | REP-04 |
| App shell | APP-01…04 (axum scaffold only) | APP-02 CORS active | (reused) |

Phase exit criterion (all phases): every Must requirement of the phase has its acceptance tests passing in CI against the fixture corpus.

---

## 7. Open questions

1. **xAPI 2.0** (IEEE 9274.1.1-2023) — baseline is 1.0.3 (what deployed content emits today). *Current disposition: out of Phase 2; keep 1.0.3 as the accepted version.* If admitted later, `/about` must advertise `2.0.0` and FR-LRS-06's accept/reject set changes (it currently accepts `1.0.x`).
2. **SCORM 2004 sequencing engine** — FR-S20-08 keeps it out of Phase 1 honestly. Decide post-Phase-1 whether full SN execution (or adoption of an existing engine) is worth its considerable cost.
3. **SCORM 2004 edition split** — 3rd vs 4th Ed. differences need a per-rule edition tag. `adl.data` (shared buckets) is a *4th-Edition-only* feature. *Current disposition: `adl.data` support is **Should** for Phase 1, edition-tagged; a 3rd-Ed package reading `adl.data` must get `401` (undefined element), not a false content finding.*
4. **xAPI attachments & statement signing** — FR-LRS-08 marks signing validation as Could; revisit with real-world demand.
5. **Saved sessions** — persisting sessions across app restarts (project files) is currently out of scope; revisit if users ask to reopen old runs rather than re-export reports.
6. **Report signing** — tamper-evident (signed) conformance reports could matter for vendor acceptance workflows; unscheduled.

---

## 8. Document history

| Version | Date | Change |
|---|---|---|
| 0.1 | 2026-06-07 | Initial draft — full-product FSD, Phases 1–3 |
