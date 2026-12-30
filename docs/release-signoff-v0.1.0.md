# 1.0.0 release sign-off (planned as v0.1.0)

This was planned as the gate before tagging `v0.1.0`. The maintainer chose to number the
first full release `1.0.0` and to publish it before this sheet is complete
(`decisions.md` 2026-12-24), so the checks below continue after the release and are
recorded here. The sign-off needs two conditions:

1. **FSD §6 phase gate** — every Phase-1 Must FR's acceptance tests green in CI
   (`npm run verify` on all three OSes). This is automated.
2. **Human checkpoint #4** — the on-device smoke below passes on **macOS, Windows, and
   Linux**, with at least one real-world authoring-tool package.

Procedures for each case live in [`smoke-checklist.md`](smoke-checklist.md); the
release-build dry-run is in [`SMOKE.md`](SMOKE.md) §4. This file is just the sign-off
record — fill the cells `✅` / `❌` (with a note on any ❌), and a `❌` on a **🔴
blocking** case is release-stopping.

---

## 0. CI gate (automated)

- [ ] `verify` green on `ubuntu-latest`, `macos-latest`, `windows-latest` for the tagged commit.
- [ ] Release bundles build on all three OSes (`release.yml` dispatch / `build.yml`): universal macOS `.dmg`, Ubuntu AppImage + `.deb`, Windows `.msi`/`.exe`.
- [ ] macOS `.dmg` is signed **and** notarized (stapled); the app opens without a Gatekeeper block. (Windows is knowingly unsigned this release.)

## 1. Prep (per OS)

Build/grab the bundle for the OS, install it, and build the smoke fixtures —
`./scripts/smoke-fixtures.sh` plus the zip loop in `smoke-checklist.md` §Prep (now
including `selftest/init-reader-2004`). Then run the cases below **against the installed
release build**, not `tauri dev` (except B3, which is dev-only).

## 2. On-device smoke — fill per OS

Case ids and pass criteria are defined in `smoke-checklist.md`. 🔴 = blocking.

| Case | What it proves | macOS | Windows | Linux |
|------|----------------|:-----:|:-------:|:-----:|
| 🔴 **B1** | `findAPI` resolves in-frame + live capture streams in order | | | |
| 🔴 **A1** | Isolation: content can't reach IPC, navigate top, or read inspector DOM (incl. the activated top-nav **write**) | | | |
| **B2** | CMI data-model browser shows live values / history / permissions | | | |
| **B3** | Reload reconstruction *(dev mode only — run once, any OS)* | | | |
| **B4** | 2004 runtime end-to-end | | | |
| **B5** | Invalid-state finding surfaces live (doesn't read clean) | | | |
| **B6** | 1.2 seeded launch context read back (identity / `launch_data` / `masteryscore`) | | | |
| **B6b** | 2004 measure-init read back (`completion_threshold` 0.8 / `scaled_passing_score` 0.6) | | | |
| **B7** | Suspend / resume + reset | | | |
| **B8** | Force-kill → abnormal termination + never-terminated finding | | | |
| **A2** | Static (API-less) SCO with relative assets renders | | | |
| **A3** | Inspector loads under the strict production CSP | | | |
| **Flow** | Multi-SCO `continue` walk: 3-SCO course auto-advances → three sessions (`SMOKE.md` §5) | | | |
| **Basic loads** | `scorm12/minimal`, `scorm2004/minimal` load, launch, export | | | |

> Note: the make-or-break (B1/A1) was confirmed on **macOS/WKWebView** during the
> Sprint-3/4 SPIKE (`decisions.md` 2026-06-09); **reconfirm on the installed release
> build**, and the **Windows/WebView2 and Linux/WebKitGTK legs remain outstanding** —
> they are the load-bearing per-engine gaps before LCH-02 is fully discharged.
>
> **Revival sprint (2026-11):** the stack changed under the June macOS results
> (scorm-again 3.0.5 → 3.5.0, Tauri 2.11 → 2.12, the `request_valid.choice` seed fix),
> so fill **every** column, macOS included, from a build of the current `main`. **Flow**
> now expects `choice.{target=nope} = false` (see `decisions.md` 2026-11-28).

## 3. Real-world packages (checkpoint #4)

Load ≥1 real authoring-tool / ADL package (kept in the gitignored `fixtures-local/`,
not in-repo) on each OS and confirm: it loads, launches, the live log + verdict are
sensible, and a JSON + HTML report exports and re-opens.

- [ ] macOS — package(s): _____________________
- [ ] Windows — package(s): _____________________
- [ ] Linux — package(s): _____________________

## 4. Zero-egress confirmation (APP-03)

CI guards no-HTTP-client / loopback-only / content connects to its own origin only. For the release, do the
literal check once: run a full SCORM session under a packet capture and confirm **no
outbound traffic** (runbook in `SMOKE.md`).

- [ ] Packet capture over a full session shows zero egress. OS used: __________

## 5. Performance spot-check (NFR-04)

Headless metrics are scripted (`npm run perf`, far under budget). On-device, spot-check
the human-perceptible ones against the budgets in `PERF.md`:

- [ ] Cold start within budget.  - [ ] 100 MB package ingest stays responsive.  - [ ] Event-path latency p95 within budget.

## 6. Go / no-go

All 🔴 cases pass on all three OSes, no open ❌, CI gate green.

- **Decision:** ☐ GO  ☐ NO-GO
- **Signed off by:** ____________________   **Date:** ____________
- **Tagged commit:** ____________________
- **Notes / waived items:** ____________________________________________

The release itself: **Actions → release → Run workflow** with version `1.0.0`, stage
`release` and the pre-release box unticked (the run stamps `1.0.0` into the app; see
`decisions.md` 2026-12-24), check the draft's installers, then publish the draft, which
creates the `v1.0.0` tag. If it is published on another day than the `[1.0.0]` heading in
`CHANGELOG.md` says, correct that date. On GO, fill the lines above and check the
remaining boxes in `docs/conformica-sprint-plan.md` Sprint 8.
