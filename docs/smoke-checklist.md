# Conformica — on-device smoke checklist

The verify suite (`npm run verify`) can't launch the webviews, so a set of
behaviors are only provable by running the built app on real engines — the
custom-scheme content serving, the cross-origin isolation, and the SCORM runtime
spine (the `findAPI` make-or-break). This checklist is the reference for the
sprint plan's **human checkpoint #1** (Sprint 3) and **#2** (Sprint 5).

Run it after any change to content serving, the wrapper/runtime, the CSP, or the
capabilities. Cases are ordered by priority; the two **make-or-break** cases are
marked 🔴 — a failure there means stop and escalate, not work around.

**Results so far** — macOS/WKWebView: 🔴 **B1**, 🔴 **A1**, 🟠 **B2** all ✅
(2026-06-09; both make-or-break gates green — see `decisions.md`). Windows/WebView2
and Linux/WebKitGTK: **pending** (the IPC-isolation guarantee is per-engine).

## Prep

**Build/run** — test both modes; they use different CSPs:

- `npm run tauri dev` — easiest; has a console for `SecurityError`/IPC errors. Uses `app.security.devCsp`.
- `npm run tauri build`, then launch the bundle — validates the **strict production `csp`**.

**Zip the fixtures** — the app loads `.zip`, and `imsmanifest.xml` must be at the **zip root**:

```bash
# macOS / Linux
for d in selftest/scorm12 hostile scorm12/relative-assets scorm12/minimal scorm2004/minimal; do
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

Load `hostile.zip`. The probe page must show **all three `BLOCKED ✓`**:

- `tauri-ipc` BLOCKED — no IPC bridge reachable
- `inspector-dom` BLOCKED — reading `window.top.document` (the cross-origin
  inspector) throws; the SCO's `window.parent` is the same-origin wrapper, which
  it may read, so the probe targets `window.top`
- `top-navigation` BLOCKED — touching `window.top.location` throws

Any `LEAKED ✗` = untrusted content escaped its boundary → **escalate.**

### 🟠 B2 — CMI data-model browser (FR-UI-03)

Same run as B1: the **Data model** list (right pane, under Findings) shows
`cmi.core.lesson_status` = `completed`.

### 🟠 B3 — Reload reconstruction (FR-SES-01) — *dev mode only*

After B1, reload the webview (Cmd/Ctrl-R). The call log and data model
**repopulate** from the Rust store rather than going empty.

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
version are shown, zero error findings.

## Not yet covered (need new self-test SCOs)

These Sprint-4/5 behaviors are headless-tested but have no on-device fixture yet:

- **2004 runtime** end-to-end (only a 1.2 self-test SCO exists)
- **Invalid-state findings** live (a SCO calling `GetValue` before `Initialize`)
- **Seeded init values** visible (a SCO reading back `student_id` / `launch_data`)
- **Suspend/resume** (a SCO setting `exit=suspend` + `suspend_data`, then relaunch)
