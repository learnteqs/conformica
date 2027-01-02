<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/logo-dark.svg">
    <img src="site/logo-light.svg" alt="Conformica" width="360">
  </picture>
</h1>

**A local-first, open-source conformance lab for e-learning content.**

> **Supports SCORM 1.2 and SCORM 2004 today.** xAPI, cmi5, and AICC are planned but **not supported yet**. **Version 1.0** is out: on Windows from the [Microsoft Store](https://apps.microsoft.com/detail/9P6WH9TV1JSK), and with installers for macOS, Windows, and Linux on the [Releases page](https://github.com/learnteqs/conformica/releases). On-device testing is still under way, on Windows and Linux too, so please report anything that misbehaves. Stars, issues, and contributions are welcome.

**New here?** Read the [user guide](https://learnteqs.github.io/conformica/guide.html): from a course's zip file to a report you can share.

Think Wireshark or Postman, but for learning packages — load any course, watch every conversation it has with the LMS, and get told exactly where it conforms and where it breaks.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![SCORM 1.2 / 2004: supported](https://img.shields.io/badge/SCORM%201.2%20%2F%202004-supported-brightgreen)
![Status: 1.0, testing continues](https://img.shields.io/badge/status-1.0%2C%20testing%20continues-yellowgreen)
[![Latest release](https://img.shields.io/github/v/release/learnteqs/conformica?include_prereleases&label=download)](https://github.com/learnteqs/conformica/releases)

An open-source initiative by [Learnteq Solutions](https://learnteq.com).

---

## Why

If you build, sell, or host e-learning content, you eventually have to answer one question: *will this package actually work, and does it follow the spec?* Today the options are poor — the old open tool (RELOAD) is long dead, the official test suites are aging, and the de facto modern checker is proprietary and cloud-based, meaning you upload your courseware to someone else's servers to test it.

Conformica is the open, local-first answer: it never sends your content anywhere.

## What it is

Every e-learning spec is, underneath, just a different way for content to **talk to the LMS**, and Conformica's job is the same for all of them — intercept that conversation, show every message live, validate it against the spec, and produce a conformance report.

It is a cross-platform desktop app. Today it does this for **SCORM 1.2 and 2004** packages; the other specs are on the [roadmap](#roadmap). It:

1. **Ingests a package** — drag in a `.zip`; it detects the format and parses/validates the manifest.
2. **Launches it in a sandboxed webview** — the content runs exactly as a learner would see it.
3. **Provides the LMS side, locally** — an embedded SCORM 1.2 / 2004 API adapter running on your machine. (An xAPI Learning Record Store, cmi5 launch service, and AICC listener are planned.)
4. **Shows everything live** — every API call and every data-model value, as it happens.
5. **Validates and reports** — flags spec violations and exports a shareable conformance report.

No upload, no cloud account, no server to deploy.

## Supported formats

| Spec | Status |
|---|---|
| SCORM 1.2 / 2004 | **Supported** (Phase 1) in version 1.0. On-device testing continues. |

## Roadmap

These specs are planned and **not supported yet**:

- **xAPI and cmi5** (Phase 2): an embedded Learning Record Store and a cmi5 launch service.
- **AICC** (Phase 3): an AICC HACP listener.

## What it is *not*

- **Not an authoring tool.** It tests and inspects content; it does not create it.
- **Not a full LMS.** It provides just enough of the LMS side to exercise and validate content.
- **Not a hosted service.** It runs locally; nothing is uploaded.

## Built with

Tauri (Rust) for the desktop shell and an in-process [axum](https://github.com/tokio-rs/axum) HTTP server, a React + TypeScript inspector UI, and [`scorm-again`](https://github.com/jcputney/scorm-again) for the SCORM runtime. See [`docs/conformica-architecture-phase1.md`](docs/conformica-architecture-phase1.md) for the full architecture and [`docs/conformica-pitch.md`](docs/conformica-pitch.md) for the vision.

## Download

On Windows, the easiest way is the [Microsoft Store](https://apps.microsoft.com/detail/9P6WH9TV1JSK). Installers for all three systems are attached to the latest release on the [Releases page](https://github.com/learnteqs/conformica/releases). On-device testing of 1.0 is still under way, on Windows and Linux too, so please report anything that misbehaves. The macOS app is **signed and notarized** by Apple, and the Store signs the Windows app it installs; the Windows and Linux installers on the Releases page are **not signed**.

| System | File | On first open |
|---|---|---|
| macOS (Apple Silicon and Intel) | `.dmg` | Signed with a Developer ID certificate and notarized by Apple. macOS asks once to confirm you want to open an app downloaded from the internet. |
| Windows 10 (version 1809) or later, 64-bit | [Microsoft Store](https://apps.microsoft.com/detail/9P6WH9TV1JSK) | Signed through the Store, so it installs without a warning. The Store keeps it up to date. |
| Windows | `.msi` or setup `.exe` | Not signed, so Windows may warn twice. If Edge holds the download back, open the **…** menu next to it in Downloads and choose **Keep → Show more → Keep anyway** (in Chrome, keep it from the Downloads list). When you open it, SmartScreen may warn: choose **More info → Run anyway**. |
| Linux | AppImage, `.deb`, or `.rpm` | Unsigned, as is usual for these formats. Make the AppImage executable before you run it. |

On a Mac with [Homebrew](https://brew.sh), you can install it from [Learnteq's tap](https://github.com/learnteqs/homebrew-tap) instead:

```bash
brew install --cask learnteqs/tap/conformica
```

On Windows, you can also install it from a terminal with [winget](https://learn.microsoft.com/en-us/windows/package-manager/winget/), which comes with Windows 11 and up-to-date Windows 10:

```powershell
winget install Learnteq.Conformica
```

winget installs the setup `.exe`, without the browser and SmartScreen warnings. Microsoft reviews each version before winget offers it, so a new one can arrive there later than on the Releases page.

To uninstall Conformica, follow the steps for your system in [How to uninstall Conformica](https://learnteqs.github.io/conformica/#uninstall) on the website.

Found a package that misbehaves, or an installer that does? Please [open an issue](https://github.com/learnteqs/conformica/issues).

## Building from source

Prerequisites: [Rust](https://rustup.rs) (the version is pinned in `rust-toolchain.toml` and installed automatically on first build), Node.js 24 (see `.nvmrc`), and the [Tauri platform prerequisites](https://tauri.app/start/prerequisites/) for your OS. See [CONTRIBUTING.md](CONTRIBUTING.md#development-setup) for OS-specific details.

```bash
git clone https://github.com/learnteqs/conformica.git
cd conformica
npm install
npm run tauri dev      # run the app in development
npm run verify         # the full check suite (lint, tests, build) — same as CI
npm run tauri build    # produce a release binary
```

The check suite (`npm run verify`) and release builds run on macOS, Windows, and Linux in CI.

## Quickstart

New to SCORM testing? The [user guide](https://learnteqs.github.io/conformica/guide.html) explains it in plain language, with pictures and sample courses: open a course, play it, read the result and save the report.

With the app running (an installed release, `npm run tauri dev`, or a binary from `npm run tauri build`):

1. **Load a package** — drag a SCORM `.zip` onto the window, or use **File ▸ Open package…**. It's extracted into a private workspace (defended against zip-slip and decompression bombs), with the detected format/version and a SHA-256.
2. **Inspect the manifest** — browse the `imsmanifest.xml` tree and its validation findings.
3. **Launch a SCO** — click a launchable item to run it in the sandboxed content frame, with an editable simulated learner.
4. **Watch it talk to the LMS** — the live **API-call log** (filter / search / copy), the **CMI data-model browser** (current values, per-element write history and permissions), and the **conformance panel** — a coverage-qualified verdict with findings grouped by severity that jump to the call that triggered them.
5. **Export a report** — a self-describing, versioned JSON plus a single-file offline HTML, to share or archive.

Everything runs locally — no upload, no account. (Conformica supports **SCORM 1.2 / 2004** today; xAPI, cmi5, and AICC arrive in later phases.)

## Contributing

Contributions are very welcome — see [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md). Good first areas: testing against real-world packages and filing the ones that misbehave.

## License

[MIT](LICENSE) © Learnteq Solutions.

## Acknowledgements

Conformica is a spiritual successor to **RELOAD**, the JISC-funded tool a generation of e-learning developers relied on. It stands on the shoulders of [`scorm-again`](https://github.com/jcputney/scorm-again) for the SCORM runtime, and the broader ADL and e-learning standards community whose specifications make conformance testing possible.
