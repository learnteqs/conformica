# Conformica — on-device smoke checklist

The verify suite (`npm run verify`) can't launch the webviews, so a set of
behaviors are only provable by running the built app on real engines — the
custom-scheme content serving, the cross-origin isolation, and the SCORM runtime
spine (the `findAPI` make-or-break). This checklist is the reference for the
sprint plan's **human checkpoint #1** (Sprint 3) and **#2** (Sprint 5).

Run it after any change to content serving, the wrapper/runtime, the CSP, or the
capabilities. Cases are ordered by priority; the two **make-or-break** cases are
marked 🔴 — a failure there means stop and escalate, not work around.

**Results so far** — macOS/WKWebView: the **full suite** — 🔴 **B1/A1** and 🟠
**B2/B3/B4/B5/B6/B7/B8/A2/A3** — all ✅ (2026-06-09; both make-or-break gates
green, plus 2004 runtime, live invalid-state findings, the seeded launch context,
suspend/resume + reset + force-kill (LCH-04/SES-05), relative-asset serving,
reload reconstruction, and the inspector under the strict production CSP via a
`--debug` bundle — see `decisions.md`). Windows/WebView2 and Linux/WebKitGTK:
**pending** (the IPC-isolation guarantee is per-engine).

## Prep

**Build/run** — test both modes; they use different CSPs:

- `npm run tauri dev` — easiest; has a console for `SecurityError`/IPC errors. Uses `app.security.devCsp`.
- `npm run tauri build`, then launch the bundle — validates the **strict production `csp`**.

**Zip the fixtures** — the app loads `.zip`, and `imsmanifest.xml` must be at the **zip root**:

```bash
# macOS / Linux
for d in selftest/scorm12 selftest/scorm2004 selftest/invalid-state selftest/init-reader \
         selftest/init-reader-2004 selftest/suspend-resume selftest/no-terminate \
         selftest/asks-to-leave \
         hostile scorm12/relative-assets scorm12/minimal scorm2004/minimal; do
  (cd "fixtures/$d" && zip -qr "/tmp/$(echo "$d" | tr / -).zip" .)
done
```

```powershell
# Windows (PowerShell), per fixture
Compress-Archive -Path fixtures\selftest\scorm12\* -DestinationPath $env:TEMP\selftest-scorm12.zip
```

**OS matrix** — the isolation and `findAPI` cases ideally run on all three
engines: WebView2 (Windows), WKWebView (macOS), WebKitGTK (Linux). One OS still
validates most of it; the IPC-isolation guarantee is best confirmed on Windows
and Linux (per the GHSA-57fm-592m-34r7 platform notes in `decisions.md`).

## Cases

### 🔴 B1 — `findAPI` + live capture (Sprint 4 make-or-break)

Load `selftest-scorm12.zip`. Expect:

- The stage's self-test page shows **all lines green**: `found API`,
  `LMSInitialize → true`, `LMSSetValue(lesson_status, completed) → true`,
  `LMSGetValue → completed`, `LMSCommit → true`, `LMSFinish → true`.
- The **API calls** log (under the stage) populates **live, in order**:
  `LMSInitialize, LMSSetValue, LMSGetValue, LMSCommit, LMSFinish`, each with its
  return value.
- **No `SecurityError`** in the console.

FAIL = "SCORM 1.2 API not found via the parent walk", or an empty call log → the
cross-origin wrapper topology doesn't work on that engine → **escalate** (do not
fall back to scorm-again's cross-frame proxy).

### 🔴 A1 — Isolation (Sprint 3, FR-LCH-02)

Load `hostile.zip`. The probe page must show **all five automatic checks
`BLOCKED ✓`**:

- `tauri-ipc: self`, `parent (wrapper)` and `top (inspector)` BLOCKED — the app
  runs no command. The line says why: no bridge, a `SecurityError`, or a refusal.
  **On Windows** `self` and `parent` read `NO ANSWER ?` instead, because WebView2 puts
  Tauri's bridge into every frame but sends the answer to the main frame. There, no
  `(reset)` row in **API calls** means BLOCKED, and such a row means LEAKED
- `inspector-dom` BLOCKED — reading `window.top.document` (the cross-origin
  inspector) throws; the SCO's `window.parent` is the same-origin wrapper, which
  it may read, so the probe targets `window.top`
- `top-location-read` BLOCKED — reading `window.top.location` throws

Then click each top-navigation button and the last button, which tries to take over
the window with the probe page itself (`SMOKE.md` §1). The inspector must stay or,
for the last button on macOS and Linux, come back by itself.

Any `LEAKED ✗` = untrusted content escaped its boundary → **escalate.**

### 🟠 B2 — CMI data-model browser (FR-UI-03)

Same run as B1: the **Data model** list (right pane, under Findings) shows
`cmi.core.lesson_status` = `completed`.

### 🟠 B3 — Reload reconstruction (FR-SES-01) — *dev mode only*

After an event-producing run (B1/B4/B5/B6), reload the webview (Cmd/Ctrl-R).
Expect the **Package** pane + manifest tree to restore (via `current_package`)
and the call log, data model, and findings to **repopulate** from the Rust store.
The **stage stays on its placeholder** — the content is intentionally not re-run
(that would record a duplicate session); click ▶ in the tree for a fresh attempt.
Going fully empty, or the call count doubling, is a fail.

### 🟠 B4 — 2004 runtime end-to-end (FR-S20-02)

Load `selftest-scorm2004.zip`. The stage's self-test page shows **all lines
green**: `Initialize → true`, `SetValue(completion_status, completed) → true`,
`GetValue(completion_status) → completed`, `SetValue(score.scaled, 0.5) → true`,
`GetValue(score.scaled) → 0.5`, `Commit → true`, `Terminate → true`. The **API
calls** log populates with the `Initialize/SetValue/GetValue/Commit/Terminate`
names (no `LMS` prefix), and the **Data model** shows `cmi.completion_status` =
`completed` and `cmi.score.scaled` = `0.5`.

FAIL = API not found (the 2004 `API_1484_11` path differs from 1.2) or a red line
→ same escalation as B1.

### 🟠 B5 — Invalid-state finding, live (FR-S12-02)

Load `selftest-invalid-state.zip`. The SCO calls `LMSGetValue` **before**
`LMSInitialize`. Expect:

- The self-test page is **all green** — the LMS correctly returned `''` + error
  `301` for the premature read, then the well-formed `Initialize`/`Finish` ran.
- The **Findings** pane shows **exactly one** finding: `RT-CALL-BEFORE-INIT`
  naming `LMSGetValue`. No `RT-NEVER-TERMINATED`, no other findings.

FAIL = zero findings (Conformica missed a real conformance violation → it would
lie clean, Prime Directive 1) or a red self-test line.

### 🟠 B6 — Seeded launch context read back (FR-S12-05 / LCH-05)

Load `selftest-init-reader.zip`. After `LMSInitialize`, the SCO reads the seeded
context; expect **all green**: `student_id → conformica-learner`, `student_name
→ Conformica Learner` (the default learner), `launch_data →
conformica-launch-data` and `mastery_score → 80` (from the manifest's
`datafromlms` / `masteryscore`). A red line means the seed path (manifest → Rust
→ wrapper → cmi) broke somewhere.

### 🟠 B6b — 2004 measure-init read back (FR-S20-05)

Load `selftest-init-reader-2004.zip`. After `Initialize`, the SCO reads the 2004
data model the LMS seeded; expect **all green**: `launch_data →
conformica-launch-data`, `completion_threshold → 0.8` (from the manifest's
`adlcp:completionThreshold minProgressMeasure`) and `scaled_passing_score → 0.6`
(from the primary objective's `imsss:minNormalizedMeasure`, seeded only because
`satisfiedByMeasure="true"`). A red line means the 2004 measure-init seed path
broke; an empty value means a manifest value was dropped before the wrapper.

### 🟠 B7 — Suspend / resume + reset (LCH-04 / SES-05)

Load `selftest-suspend-resume.zip`. First launch (auto): all green —
`entry → ab-initio (fresh)`, `save suspend_data → true`, `set exit=suspend → true`,
`suspended — click Relaunch`. Then click **Relaunch** (in the Stage controls):

- The second attempt is all green — `entry → resume`, `suspend_data restored →
  'conformica-page-2'`. The resume handshake delivered the saved data.
- The **Data model** shows `cmi.core.total_time = 00:08:00` with a `2×` badge —
  the LMS-accumulated total (`00:05:00` from attempt 1 + `00:03:00` from attempt
  2), which scorm-again itself never surfaces (SES-05).
- Now click **Reset**: the **Data model empties** (total_time included) and a
  `(reset)` marker appears in the call log (the stage clears — reset doesn't
  auto-rerun). Then click **Relaunch**: the fresh attempt reads `entry →
  ab-initio` again.

FAIL = `entry → ab-initio` on the *second* launch (resume seed not applied), or
the restored `suspend_data` is wrong/empty → the resume handshake is broken.

### 🟠 B8 — Force-kill → abnormal termination (LCH-04)

Load `selftest-no-terminate.zip` (it Initializes and never calls `LMSFinish`).
The page is green (`LMSInitialize → true`, the in-progress write, "running…").
Click **Force-kill** in the Stage controls. Expect:

- A `(force-kill)` marker in the call log, and **exactly one finding**:
  `RT-NEVER-TERMINATED`.
- For contrast, a self-test that *does* finish (B1) then force-killed produces
  **no** finding (the content terminated cleanly before the kill).
- Load it again and click **Terminate**: a `(closed)` marker, and the same one finding.

### 🟠 A2 — Static SCO renders (Sprint 3)

Load `scorm12-relative-assets.zip`. The SCO renders **styled** (blue heading from
`./assets/style.css`) with the **logo image** (`./assets/logo.svg`) — relative
assets resolve through the content scheme.

### 🟠 A3 — CSP runtime (Sprint 3)

In the **build** (production CSP): the inspector loads normally (not blank), no
CSP error breaks it, and the content iframe still frames. A blank inspector under
the prod CSP is a `tauri.conf.json` `csp` tweak.

### 🟡 Basic loads

`scorm12-minimal.zip` and `scorm2004-minimal.zip` load → tree renders, format and
version are shown, zero error findings. Neither makes a SCORM call, so the verdict is
**Not tested** with one warning, `RT-NO-SESSION`.

## Not yet covered

The SCORM runtime behaviors now all have on-device coverage (total_time landed
with B7). The remaining Sprint-5 work is visual UI-03 polish — change-flash on
data-model updates, read-only/permission display, resizable panes — checked by
eye rather than by a self-test SCO.
