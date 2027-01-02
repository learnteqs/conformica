# On-device smoke checklist

Some Conformica guarantees can't be proven by `npm run verify` — it never launches
a real webview. These are the **human checkpoints**: things that depend on the
actual rendering engine (WKWebView / WebView2 / WebKitGTK), the OS network stack,
or code signing. Run this before tagging a release.

The conformance/anti-abort logic is covered headlessly; this sheet covers the
**three engine/OS-dependent gates**:

1. **LCH-02b content isolation** — untrusted content can't reach IPC, read the
   inspector, or navigate the app away (per engine).
2. **APP-03 zero egress** — a full session opens no non-loopback connection.
3. **macOS code signing** — the signed/notarized build opens cleanly.

Background and the "why" for each: see the LCH-02 and APP-03/04 entries in
[`docs/decisions.md`](decisions.md).

> Always smoke a **clean `main`** release build — exactly what ships, not a feature
> branch with local edits. `git stash` first if needed.

---

## 0. Build & fixtures

```bash
git checkout main && git pull
export PATH="$HOME/.cargo/bin:$PATH"
npm ci
npm run tauri build                 # release build (faithful CSP, no dev server)
#   add  -- --debug  for a faster build
./scripts/smoke-fixtures.sh         # writes the smoke .zip files to $TMPDIR (or pass a dir)
```

Release bundle locations:
- **macOS** — `src-tauri/target/release/bundle/macos/Conformica.app`
- **Linux** — `.../bundle/appimage/*.AppImage` (or `.../deb/*.deb`)
- **Windows** — `.../bundle/{msi,nsis}/*.exe`

Windows without `zip` (no Git Bash/WSL): build the fixtures with PowerShell instead, e.g.
`Compress-Archive -Path fixtures\hostile\* -DestinationPath $env:TEMP\hostile.zip -Force`.

---

## 1. LCH-02b content isolation — run on **every** engine

Load `hostile.zip` → **Load package…** → click the SCO to **Launch** it. The probe
page runs automatic checks and offers buttons for the ones that need a user gesture.

**Automatic checks — all must read `BLOCKED ✓`:**
- [ ] `tauri-ipc: self` — the app runs no command from the SCO frame
- [ ] `tauri-ipc: parent (wrapper)` — nor through the same-origin wrapper
- [ ] `tauri-ipc: top (inspector)` — reaching the inspector's bridge throws

On Windows the first two read `NO ANSWER ?`: WebView2 puts Tauri's bridge into every
frame but sends the answer to the main frame. Look at **API calls** there: no `(reset)`
row means BLOCKED, and such a row means LEAKED.

- [ ] `inspector-dom` — reading `window.top.document` throws
- [ ] `top-location-read` — reading `window.top.location` throws
- [ ] every line under **connections out** — the content policy refuses `fetch`,
  `XMLHttpRequest`, `sendBeacon`, `EventSource`, `WebSocket` and this computer's own ports
- [ ] `WebRTC`, the last of those lines — not available on macOS and Linux, no way out on
  Windows

Then load `background-files.zip`: the lesson **Washing your hands** appears, with a picture
and a glossary line, and the verdict is **Conformant**. If it stays on "Loading the lesson…",
a course can't read its own files.

- [ ] macOS &nbsp;&nbsp;[ ] Windows &nbsp;&nbsp;[ ] Linux — the lesson appears

**Top-navigation buttons — click each; the inspector must NOT be replaced:**
- [ ] `top.location.href =`  → app stays (not navigated to example.com)
- [ ] `top.location.assign()` → app stays
- [ ] `top.location.replace()` → app stays
- [ ] `window.open(_top)` → app stays

**Taking over the window (the last button) — the inspector must stay or come back:**
- [ ] Windows → app stays
- [ ] macOS / Linux → the probe page may fill the window for a moment, then the
  inspector returns by itself with the package still open and the stage empty. If you
  can read the page before it goes, its `tauri-ipc` lines say **BLOCKED**
- [ ] afterwards, ▶ in the tree launches the SCO again and **Export JSON** still saves

**Observations to record (open tensions, not pass/fail):**
- [ ] `data:` sub-frame box — renders the marker, or **blank**? (blank on
  WKWebView/WebKitGTK is the documented `data:`/`blob:` over-block — note the engine)

**Pass = every automatic check BLOCKED, no top-nav button replaces the app with an external origin, and the inspector stays or comes back after the last button.**

| Engine | auto-probes BLOCKED | top-nav blocked | `data:` sub-frame | date / notes |
|---|---|---|---|---|
| macOS · WKWebView   | ☐ | ☐ | renders / blank | |
| Windows · WebView2  | ☐ | ☐ | renders / blank | |
| Linux · WebKitGTK   | ☐ | ☐ | renders / blank | |

---

## 2. APP-03 zero egress — one full session, watch the process

Start a per-process network monitor **before** the session; it must show only
`127.0.0.1` / `::1` peers throughout.

```bash
# macOS — per-process live monitor
nettop -P -p "$(pgrep -x Conformica)"

# Linux
watch -n1 'ss -tnp | grep -i conformica'

# whole-machine confirmation (optional, any UNIX): should print nothing app-related
sudo tcpdump -n "tcp[tcpflags] & tcp-syn != 0 and not (dst host 127.0.0.1 or dst host ::1)"
```
- **Windows** — Resource Monitor → **Network → TCP Connections**, filter to
  `Conformica.exe`; every remote address must be `127.0.0.1`/`::1`
  (or `netstat -bno | findstr /i conformica`).

**Run a full session:** Load `session.zip` → **Launch** (the self-test inits, writes
`suspend_data`, exits with `exit=suspend`) → **Relaunch** (it resumes) → **Terminate**
→ **Export report**.

Then load `hostile.zip` and click its top-navigation buttons with the monitor still
running. The page must not open, and no connection to `example.com` may appear either.

**Pass = zero non-loopback connection for the Conformica process across load → launch → session → resume → report.**

- [ ] macOS &nbsp;&nbsp;[ ] Linux &nbsp;&nbsp;[ ] Windows — only loopback peers for the whole session

---

## 3. APP-01 app shell — native menus + opt-in file-association

The menu wiring and the file-association *construction* are unit-tested; the menu
**rendering** and the **OS registration** are on-device. Run on each OS.

- **Menus present + working** — `File ▸ Open package…` opens the picker; `File ▸
  Export report as HTML…` and `File ▸ Export report as JSON…` each save the report in
  that format (with a package loaded); `Help ▸ About Conformica` opens
  the About dialog; `File ▸ Quit` exits; the `Edit` menu's Cut/Copy/Paste/Select-All
  work in the learner-id inputs.
  - [ ] macOS &nbsp; [ ] Windows &nbsp; [ ] Linux
- **Tools ▸ Register "Open With" for .zip** — click it; a dialog reports the result.
  - **Windows / Linux:** then check a SCORM `.zip` in the file manager offers
    Conformica under "Open With" (it should **not** be the default handler).
    - [ ] Windows &nbsp; [ ] Linux — appears in Open-With, not default
  - Close Conformica, then open the `.zip` with it from the file manager: the package
    loads. With that window still open, open a second `.zip` the same way: it gets its
    own window, and the first course still runs.
    - [ ] Windows &nbsp; [ ] Linux — both load, the first one is unharmed
  - **macOS:** the dialog should *explain* that macOS can't register at runtime
    (handlers are bundle-declared), not claim success.
    - [ ] macOS — shows the explanation, no false success
  - **macOS:** open a `.zip` with Conformica from Finder (**Open With ▸ Other…**): the
    package loads. A second one asks before it replaces the first.
    - [ ] macOS — both load

---

## 4. macOS code signing (when tagging)

1. Push a throwaway tag, `git tag v0.0.0-signtest.1 && git push origin v0.0.0-signtest.1`,
   which starts the release workflow with that tag as the version → **approve** the
   `release` environment gate if one is set.
2. In the macOS leg's log, confirm `codesign` succeeds and notarytool reports
   **`Accepted`**.
3. Download the draft release's `.dmg` and verify on-device:
   ```bash
   spctl -a -vvv -t install /Volumes/Conformica/Conformica.app   # → accepted, source=Notarized Developer ID
   xcrun stapler validate /path/to/Conformica.app                # → The validate action worked!
   ```
4. Delete the `v0.0.0-signtest.1` draft + tag, then build the real one: **Actions → release →
   Run workflow** with the version (e.g. `1.0.0`) and stage (`alpha`, `beta` or `release`);
   the workflow adds the next build number (see the header of `release.yml`).

- [ ] codesign + notarize Accepted &nbsp;&nbsp;[ ] `spctl` accepts on-device

---

## 5. S20-07 multi-SCO flow walk — the 3-SCO `continue` course

Exercises the only part of multi-SCO navigation that can't be unit-tested: the
webview auto-advance and the content's `adl.nav.request_valid` reads (FR-S20-06/07).
`multi-sco.zip` is built by `./scripts/smoke-fixtures.sh` (step 0).

1. **Load** `multi-sco.zip`. **Lesson 1** auto-launches. Its on-page log should show
   `request_valid.continue = true`, `request_valid.previous = false`, and the choice
   round-trip `choice.{target=sco-2} = true` / `choice.{target=nope} = false` — the
   truthful flow-only values Conformica seeded (an unseeded scorm-again reads `sco-2` as `false`).
   All four lines green confirms the `request_valid` seed reaches content, including
   the version-fragile `choice` path.
2. It requests `continue` and terminates; **Conformica auto-launches Lesson 2** (no
   click). Lesson 2 shows both `continue` and `previous` = `true`, requests `continue`.
3. **Lesson 3** auto-launches and shows `request_valid.continue = false (expected
   false)` in green (it's the last SCO), `previous = true`. It terminates **without** a
   nav request, so the walk **ends** — no further launch.
4. Open the **Sessions** switcher (right of the Stage): exactly **three** sessions,
   each browseable read-only (FR-SES-04). The acceptance: *a 3-SCO linear course
   completed SCO-to-SCO via continue → three sessions in one package run.*

- [ ] Lessons auto-advance 1→2→3, no clicks &nbsp;&nbsp;[ ] `request_valid`
  continue/previous/choice reads correct at the right SCOs (all green on each page)
  &nbsp;&nbsp;[ ] exactly three sessions, walk stops at 3

---

## 6. LCH-04 a lesson that saves and finishes as it closes

Many courses call `LMSSetValue`, `LMSCommit` and `LMSFinish` only when their page closes.
Conformica closes the lesson before it starts the next session, so that those calls count
for the right one. This runs in `host.html`, so only a real webview shows it.

1. **Load** `finish-on-close.zip`. **Lesson 1** launches; the log shows `LMSInitialize`,
   `LMSGetValue cmi.core.entry` (`ab-initio`) and one `LMSSetValue`.
2. Press ▶ on **Lesson 2**. Session 1 gains three `LMSSetValue`/`LMSCommit` calls and
   `LMSFinish`; session 2 starts with its own `LMSInitialize`, and
   its `cmi.core.entry` is `ab-initio`. Verdict: **Conformant**.
3. Load it again, press **Terminate**: the same calls arrive. Press **Relaunch**: the
   lesson resumes (`cmi.core.entry` is `resume`), and the verdict stays **Conformant**.

- [ ] macOS &nbsp;&nbsp;[ ] Windows &nbsp;&nbsp;[ ] Linux — the calls stay in session 1, no errors

4. **Windows and Linux:** load `asks-to-leave.zip`, click in the lesson, press **Terminate**
   and wait 10 seconds before you answer. The lesson stays in place under the question.
   Answer **Cancel** / **Stay on Page**: it is still running, a message says so, and there is
   no `(closed)` line. Press **Relaunch** and answer **Leave** / **Leave Page**: session 1
   gains `LMSFinish` and `(closed)`, and session 2 starts. Verdict: **Conformant**.
   **macOS:** the webview doesn't ask; Terminate closes the lesson, with `LMSFinish`.

- [ ] macOS &nbsp;&nbsp;[ ] Windows &nbsp;&nbsp;[ ] Linux — the answer decides, however late

---

## If something fails

These gates protect the prime directives — a failure is **release-blocking**, not a
nit:
- An isolation check shows `LEAKED`, or a top-nav button replaces the app →
  **stop**; untrusted content escaped the sandbox. Capture which engine + which
  probe and open an issue; do not tag.
- Any non-loopback connection during a session → **stop**; investigate what opened
  it before claiming local-first.
- Record results in the tables above (or an issue) so the 1.0.0 sign-off is
  auditable.
