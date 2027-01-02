# Changelog

All notable changes to Conformica are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project aims to
follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **The File menu saves the HTML report too.** It now has **Export report as HTML...**
  and **Export report as JSON...**, the same two formats as the Export buttons in the
  Conformance pane, and with the same choices. **Export report...** used to save only
  JSON, and its name didn't say so.

### Changed

- **Findings about `imsmanifest.xml` now say which line they mean**, in the inspector and in
  the HTML and JSON reports (for example `imsmanifest.xml:12`). A missing element points at
  the element it belongs in, a duplicate identifier names every line that uses it, and a
  missing file points at the manifest line that references it instead of at the file name.
  Line numbers are the same whether the manifest is saved as UTF-8 or UTF-16 and whatever
  line endings it uses.

## [1.0.3] — 2026-12-30

Courses that read their own files in the background now run, manifests saved as UTF-16
open, and a course is kept offline more strictly. If a course got stuck on its loading
screen in 1.0.2, please test it again with this version.

### Added

- **Courses whose `imsmanifest.xml` is saved as UTF-16 now open.** XML requires every
  parser to read UTF-8 and UTF-16, and some editors and tools save manifests as UTF-16.
  Conformica used to show only "could not be read as UTF-8 text" and no course tree. Such
  a course now opens, is checked and runs like the same course in UTF-8, in either byte
  order, with or without a byte order mark.
- **New error `VAL-ENCODING-MISMATCH`: the manifest isn't in the encoding it declares.**
  The usual cause is a manifest re-saved as "Unicode" in a text editor, which leaves
  `encoding="UTF-8"` in a UTF-16 file. XML treats that as a fatal error, so strict LMSs may
  reject the course. Conformica reads the file anyway, checks the rest and reads
  **Non-conformant**. It also flags a UTF-8 file that declares UTF-16. A manifest that is
  neither UTF-8 nor UTF-16 is still reported as unreadable, now with the reason.

### Fixed

- **A course is kept offline more strictly.** WebRTC, the browser feature for video calls,
  is now off for courses on Windows and macOS, as it already was on Linux. On Windows, a
  link to another website is now stopped before anything is sent, not only before the page
  opens. A lesson that needs a live call doesn't get one in Conformica.
- **A course that loads its own files in the background now runs.** Many courses read their
  text, settings or media from files in the package (with `fetch` or `XMLHttpRequest`)
  before they show anything. Conformica refused those reads, so a sound course could hang
  on its loading screen and, once closed, read **Non-conformant** for never signing off.
  **If a course got stuck in 1.0.2 or earlier, test it again.** Such requests reach the
  course's own files and nothing else.
- **Reading a course's files works as on a web server.** An XML file keeps the encoding it
  declares, `HEAD` requests are answered, and an attempt to write (`PUT`, `DELETE`) gets
  "405 Method Not Allowed". It used to get the file, as if it had worked.
- **A lesson that asks "Leave this page?" gets the time to be answered, and "Stay" means
  stay.** Conformica removed the lesson after 5 seconds, on Windows even while the question
  was still open, and its last calls were lost. Choosing to stay removed it as well, and
  Reset, Relaunch or the next lesson went ahead. Now Conformica waits for the answer. If you
  stay, the lesson runs on and nothing else happens. The same goes for a lesson that needs
  more than 5 seconds to close: it is no longer cut off. **Force-kill** still closes a
  lesson at once. (On macOS the webview never asks, and the lesson just closes.)
- **A manifest over 1 MB is no longer reported as unreadable when a non-English letter
  falls on the 1 MB mark.** Recognising the course reads the first megabyte, and a letter
  cut in two there failed the read.
- **On Linux, the Edit menu works.** Undo and Redo were greyed out, and Cut, Copy, Paste
  and Select All did nothing when picked from the menu. A course on Linux that handles
  Ctrl+Z or Ctrl+Y itself no longer sees those keys.

### Changed

- **The rule set is now version 7**, with `VAL-ENCODING-MISMATCH`.
- **Conformica is now built with Tauri 2.13**, the framework around its window. On Linux
  this replaces the `glib` binding that has a known flaw (RUSTSEC-2024-0429); Conformica
  never called the affected function. The systems it runs on stay the same.
- **The Windows `.msi` records its installation for the whole computer**, not for the user
  who ran it, so no registry entries are left behind when someone else uninstalls it.

## [1.0.2] — 2026-12-25

Fixes for verdicts when a lesson is closed without signing off. If you test packages with
1.0.1, please update: the first entry below says which results need another look.

### Fixed

- **A lesson that never signs off no longer reads "Conformant" when you close it with
  Terminate.** If nothing was opened after it, the missing `Terminate`/`LMSFinish` went
  unnoticed. It now gets `RT-NEVER-TERMINATED` and reads **Non-conformant** as soon as it
  is closed. A lesson that signs off as it closes is still fine, and so is one that you
  haven't closed yet. **Look again at "Conformant" results from 1.0.1 or earlier for a
  single lesson, or for the last one you opened.**
- **The same goes for Reset.** The new attempt starts clean, as before, but the session
  you left now shows the error in the session history and in reports that include it.
- **macOS: quitting with Cmd+Q deletes the unpacked course.** It stayed in the temporary
  folder until the next start.
- **A sign-off that the LMS refused doesn't count as one.** After `LMSFinish("x")`, which
  returns `"false"`, the lesson counted as signed off.
- **A lesson isn't blamed for a sign-off that Conformica may have missed.** If it doesn't
  close in time, or makes so many calls that Conformica stops recording them, the result
  is **Indeterminate**. It used to be **Non-conformant** once you opened another lesson.
- **Linux: the text in the dropdowns is readable on a light desktop theme.** The
  log filters and the export scope were light text on a white background.

### Changed

- **macOS: "Privacy Policy" is in the Conformica menu.** It opens the policy in your browser.
- **The API-call log has a `(closed)` line** where a lesson was closed, after the last
  calls it made. JSON reports with full logs have it as event `kind` `"closed"`. The rule
  set is now version 6.

## [1.0.1] — 2026-12-24

Fixes for wrong verdicts and for "Open With". If you test packages with 1.0.0, please
update: some results from 1.0.0 and earlier need another look, and the entries below say
which.

### Changed

- **A lesson that makes no SCORM calls no longer reads "Conformant".** The new verdict
  **Not tested** says that nothing wrong was seen, but that there was nothing to judge
  either: no SCORM lesson was launched, or a launched one never called `Initialize`
  successfully. Such a lesson gets the new warning `RT-NO-SESSION`.
  **Look again at "Conformant" results from 1.0.0 or earlier if the API-call log shows a
  launched lesson without any calls after it.**
  - A course reads **Not tested** until every lesson you launched has made its calls.
    Launching a lesson again and getting its calls is enough.
  - A lesson that has only just started reads **Not tested** until it calls `Initialize`.
  - Items declared as assets make no calls, so they don't hold a course back. They don't
    make it conformant either: a package of assets alone reads **Not tested**.
  - An error still reads **Non-conformant**.
- **JSON report: `verdict.tier` can be `"not-tested"`**, and the rule set is now version 5.
  If you read reports with your own tools, handle the new value. The report schema says
  when it applies. A launched lesson without calls now gives `mode` `"session"` instead
  of `"static-only"`. Launch entries in the event log also name the lesson and say whether
  it is a `sco` or an `asset`.
- **The XML check on `imsmanifest.xml` is a little stricter.** Some rare manifests that
  1.0.0 read are now reported as not well-formed (`VAL-MALFORMED-XML`, Non-conformant)
  and can't be launched: a default namespace (`xmlns`) declared twice on one element, an
  instruction named `xml` in another spelling (`<?XML?>`), or a reference to a code that
  isn't a character (`&#xD800;`). XML allows none of these, so a strict LMS may refuse
  such a package too.

### Fixed

- **"Open With" loads the package.** Opening a `.zip` with Conformica from the file
  manager started the app with nothing loaded. It now opens the package, on Windows,
  Linux and macOS, and so does a path on the command line (`conformica course.zip`).
  On Windows and Linux each file opens in its own window; on macOS it opens in the
  window that is already there, after asking.
- **Linux: Tools ▸ Register "Open With" no longer makes Conformica the default app for
  `.zip` files.** It adds Conformica to the list and leaves the default as it was. If
  1.0.0 made Conformica your default, choose the menu item once more: the default goes
  back to your system's archive app. The result names the app; if you had picked another
  one before, set it again in your file manager.
- **Linux AppImage: the "Open With" entry keeps working after Conformica closes.** It
  pointed to a temporary folder that exists only while the app runs. Choose the menu
  item once more to replace an entry made by 1.0.0, and again if you move the AppImage.
- **Courses with several lessons: each lesson loads once, in its own session.** When a
  course moved on, or you launched another lesson, the lesson before it started again
  first, with the new session's settings. Usually the right lesson replaced it at once.
  Sometimes it didn't: one lesson ran twice, another never ran, and the verdict covered
  a session of the wrong lesson without saying so. Seen on Linux and macOS. On Windows
  the right lesson won every time we tried. **If you tested a multi-lesson package with
  1.0.0 or earlier, test it again.**
- **What a lesson does as it closes counts for that lesson.** Many courses save and sign
  off only when their page closes. Those last calls (`SetValue`, `Commit`, `Terminate`
  and their SCORM 1.2 names) reached Conformica after the next session had started, or
  not at all. The closed lesson was then reported as never signed off
  (`RT-NEVER-TERMINATED`), and the next one was often blamed for calls before
  `Initialize` (`RT-CALL-BEFORE-INIT`). Conformica now closes the lesson and records its
  last calls before it starts another one, and before **Terminate** and **Reset**.
  **Look again at Non-conformant results from 1.0.0 or earlier that rest on one of these
  two rules, if the lesson was followed by another lesson, Relaunch or Terminate.** Look
  again too at a Conformant result that ended with **Terminate**: a lesson that signs off
  a second time as it closes now gets `RT-CALL-AFTER-TERMINATE`. **Force-kill** still
  gives a lesson no chance to save or sign off. A lesson that signs off only in the
  `unload` event is still reported on Windows, and one that does it only in
  `beforeunload` is on macOS, because the webview there doesn't run that event.
- **A lesson no longer starts with another lesson's saved data.** If a lesson was
  suspended and you launched a different one from the manifest tree, that one started as
  a resume (`entry` = `resume`) with the first one's `suspend_data`. Only launching the
  same lesson again resumes now.
- **A second Conformica window no longer deletes the first one's course.** Every start
  cleared all extracted packages, also those another running Conformica had open.

## [1.0.0] — 2026-12-24

First full release. It was planned as `0.1.0` and is numbered `1.0.0` instead. It is
released before the on-device sign-off in `docs/release-signoff-v0.1.0.md` is complete:
testing on macOS, Windows and Linux is still under way, and reports of anything that
misbehaves are welcome in the issue tracker.

Conformica is a **local-first, MIT-licensed conformance lab for e-learning content** — think Wireshark or Postman, but for learning packages: load a
course, watch every conversation it has with the LMS, and get told exactly where it
conforms and where it breaks. Nothing is uploaded; everything runs on your machine.

**This release covers SCORM 1.2 and SCORM 2004 (all editions).** xAPI, cmi5, and AICC
are planned for later phases (see *Not in this release*).

The app has a new icon and wordmark since `0.1.0-alpha.2`.

### Load & inspect

- Drag-drop or open a `.zip` package → extracted to a per-package temp workspace, with
  zip-slip / path-escape rejection and orphan-workspace cleanup.
- Ingestion findings for truncated, encrypted, or unreadable archives — the app stays
  usable and tells you what went wrong.
- Format detection from the package descriptor (SCORM / cmi5 / xAPI / AICC); an
  unrecognized package says what it looked for, and a recognized-but-unsupported one
  says so plainly rather than guessing.
- Manifest parsing and structural validation in a single pass (no first-error abort):
  malformed XML, missing `<organizations>`, dangling `identifierref`, missing `href`,
  duplicate identifiers, missing/unreferenced files — each a distinct finding with a
  spec citation. `<imsss:sequencing>` is parsed for display only (never executed).
- Manifest tree with SCO/Asset typing, launchability, and per-node validation status.
- SHA-256 recorded at load; recent-packages list.

### Live runtime (SCORM 1.2 & 2004)

- Content launches into a sandboxed content frame hosting a real `scorm-again` LMS API
  (no commit URL); the SCO's synchronous `findAPI` resolves in-frame.
- Every API call is captured in order and streamed to the inspector live — a complete,
  reload-surviving session event log with filters (text / severity / kind / session),
  global search, and copy-as-JSON.
- **CMI data-model browser**: live values, per-element write history, and the
  content-side permission for each element (read/write vs write-only, version-correct —
  SCORM 1.2 interactions are shown write-only).
- Manifest-fed initialization: learner identity, `launch_data`, 1.2 `masteryscore`, and
  the 2004 measure thresholds (`completionThreshold` → `cmi.completion_threshold`, and
  the primary objective's `minNormalizedMeasure` → `cmi.scaled_passing_score` when
  `satisfiedByMeasure="true"`).
- Session lifecycle: terminate, force-kill (→ abnormal-termination session + a
  never-terminated finding), suspend/resume (restored `suspend_data`, `entry="resume"`),
  reset-to-fresh-attempt, and derived `total_time` accumulation.
- Multi-SCO flow navigation (continue / previous / choice in tree order); a linear
  course is walkable end to end. `adl.nav.request_valid.*` reads reflect the real
  flow-only model and never claim a navigation that can't be performed.
- Session history: browse past sessions read-only, with a session switcher coloured by
  per-session verdict; every session-control action writes an audit event.

### Conformance verdict — coverage-qualified and honest

- A pure rule engine over the captured session: SCORM 1.2 (S12-04) and 2004 (S20-04)
  rule sets — lifecycle legality, status/vocabulary, exit/entry consistency, SPM
  overruns, interaction/objective rules, mastery-score analysis (informational).
- **Every verdict is coverage-qualified** — it states which rule areas ran and which
  data-model elements were and weren't exercised, so a "conformant" never overstates
  what was tested.
- **Conformica refuses to lie about conformance.** A package it could not evaluate
  against a supported spec (recognized-but-unsupported, unrecognized, or no detected
  format) is **Indeterminate — not certified**, never "conformant". A capture truncated
  by the safety budget is likewise Indeterminate, not a clean pass.
- Findings are attributed (content vs package vs environment), with both-sided wording
  when attribution is uncertain.
- A package that declares sequencing gets the verbatim "sequencing declared but not
  exercised — navigation tested in flow-only mode" notice; Conformica issues no
  sequencing verdicts (it does not execute IMS Simple Sequencing).

### Report export

- **JSON report** against a versioned, in-repo JSON Schema — self-describing, and the
  verdict is recomputable from the findings alone (CI asserts both).
- **HTML report** — a single self-contained file, inline CSS, zero external references,
  readable without JavaScript.
- Selectable scope: which sessions to include, optional full event-log embedding, and an
  optional CMI data-model dump — each scoped consistently so a report never mixes data
  from sessions it doesn't describe. A mandatory note discloses that learner identity is
  simulated.

### Safety & privacy

- **Zero egress by construction** — no HTTP client, the in-process server binds loopback
  only, and content is served under a `connect-src 'none'` CSP; nothing leaves the
  machine. (CI guards these invariants; full packet-capture confirmation is part of the
  on-device smoke.)
- Content isolation: the package runs cross-origin to the inspector and cannot use the
  app's commands or read the inspector DOM, and if it replaces the inspector window, the
  inspector comes back. A self-checking hostile fixture exercises each forbidden action.
- **Hardening since `0.1.0-alpha.2`:** course content can no longer use the app's own
  commands from any frame or window, the app's window returns if a course replaces it,
  and reports are written only where you pick in the save dialog. If you use
  `0.1.0-alpha.2`, please update to `1.0.0`.
- Fuzz-hardened ingest and runtime: a malformed/adversarial package corpus (zip bombs,
  XML node bombs, undeclared-namespace storms, call storms, oversized values) produces
  zero process aborts — any package-induced crash is treated as release-blocking.

### Packaging & platforms

- Installers built for all three desktop OSes from CI: a universal macOS `.dmg`
  (signed + notarized), an Ubuntu AppImage / `.deb`, and a Windows `.msi` / `.exe`.
  The Windows installer is **unsigned** in this release (Authenticode signing is a
  tracked follow-up). A continuous unsigned 3-OS bundle build also runs on packaging
  changes, so a bundle-config regression is caught in CI.
- Native menus (File / Edit / Tools / Help), an About dialog with a license inventory,
  and opt-in OS file-association for `.zip` packages (Windows/Linux; macOS declines
  honestly).

### Not in this release

- **xAPI, cmi5, and AICC** — planned for Phases 2–3.
- A handful of Phase-1 polish items are deferred to a later pass: recording a resume as
  a launch event (LCH-04), wall-clock (vs attempt-epoch) timestamps on lifecycle
  markers, jump-links from a CMI element to its write events in the data-model browser,
  and manifest line numbers in findings. (The conformance panel's jump-links to
  triggering events did ship.)
- Some acceptance criteria are confirmed **on-device** rather than in headless CI (the
  3-OS isolation legs, menu rendering, packet-capture zero-egress, cold-start/latency,
  and the multi-SCO walk) — see `docs/smoke-checklist.md`.

### Install

Installers for macOS (signed and notarized), Windows and Linux are attached to the
release on the Releases page; on a Mac, `brew install --cask learnteqs/tap/conformica`
also installs it. Or build from source — see the README (`npm run verify` and the
release builds run on macOS, Windows, and Linux in CI).

## [0.1.0-alpha.2] — pre-release

The same app as `0.1.0-alpha.1`, rebuilt so that the macOS download is signed with a
Developer ID certificate and notarized by Apple, and opens without the Open Anyway
step. Windows and Linux installers are unsigned, as before. It is still a pre-release:
the on-device checks in `docs/release-signoff-v0.1.0.md` are open. The app, its
installers and every report it exports identify themselves as `0.1.0-alpha.2`.

## [0.1.0-alpha.1] — pre-release

An early build of the feature set described above (released as `1.0.0`), published so the app can be
tried without building from source. It is **not** the signed-off `0.1.0`: the on-device
release checks in `docs/release-signoff-v0.1.0.md` are still open. The app, its
installers and every report it exports identify themselves as `0.1.0-alpha.1`.

[Unreleased]: https://github.com/learnteqs/conformica/compare/v1.0.3...main
[1.0.3]: https://github.com/learnteqs/conformica/releases/tag/v1.0.3
[1.0.2]: https://github.com/learnteqs/conformica/releases/tag/v1.0.2
[1.0.1]: https://github.com/learnteqs/conformica/releases/tag/v1.0.1
[1.0.0]: https://github.com/learnteqs/conformica/releases/tag/v1.0.0
[0.1.0-alpha.2]: https://github.com/learnteqs/conformica/releases/tag/v0.1.0-alpha.2
[0.1.0-alpha.1]: https://github.com/learnteqs/conformica/releases/tag/v0.1.0-alpha.1
