# Conformica

**A local-first, open-source conformance lab for e-learning content.**

Think Wireshark or Postman, but for learning packages — load any course, watch every conversation it has with the LMS, and get told exactly where it conforms and where it breaks.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Status: early development](https://img.shields.io/badge/status-early%20development-orange)

> **Status:** Early development. Phase 1 (SCORM 1.2 / 2004) is in progress; not yet released. Stars, issues, and contributions are welcome.

An open-source initiative by [Learnteq Solutions](https://learnteq.com).

---

## Why

If you build, sell, or host e-learning content, you eventually have to answer one question: *will this package actually work, and does it follow the spec?* Today the options are poor — the old open tool (RELOAD) is long dead, the official test suites are aging, and the de facto modern checker is proprietary and cloud-based, meaning you upload your courseware to someone else's servers to test it.

Conformica is the open, local-first answer: it never sends your content anywhere.

## What it is

Every e-learning spec is, underneath, just a different way for content to **talk to the LMS**, and Conformica's job is the same for all of them — intercept that conversation, show every message live, validate it against the spec, and produce a conformance report.

It is a cross-platform desktop app that:

1. **Ingests a package** — drag in a `.zip`; it detects the format and parses/validates the manifest.
2. **Launches it in a sandboxed webview** — the content runs exactly as a learner would see it.
3. **Provides the LMS side, locally** — an embedded SCORM API adapter, AICC listener, xAPI Learning Record Store, and cmi5 launch service, all running on your machine.
4. **Shows everything live** — every API call, every data-model value, every xAPI statement, as it happens.
5. **Validates and reports** — flags spec violations and exports a shareable conformance report.

No upload, no cloud account, no server to deploy.

## Supported formats

| Spec | Status |
|---|---|
| SCORM 1.2 / 2004 | Phase 1 — in progress |
| xAPI & cmi5 | Phase 2 — planned |
| AICC | Phase 3 — planned |

## What it is *not*

- **Not an authoring tool.** It tests and inspects content; it does not create it.
- **Not a full LMS.** It provides just enough of the LMS side to exercise and validate content.
- **Not a hosted service.** It runs locally; nothing is uploaded.

## Built with

Tauri (Rust) for the desktop shell and an in-process [axum](https://github.com/tokio-rs/axum) HTTP server, a React + TypeScript inspector UI, and [`scorm-again`](https://github.com/jcputney/scorm-again) for the SCORM runtime. See [`docs/conformica-architecture-phase1.md`](docs/conformica-architecture-phase1.md) for the full architecture and [`docs/conformica-pitch.md`](docs/conformica-pitch.md) for the vision.

## Building from source

Prerequisites: [Rust](https://rustup.rs) (the version is pinned in `rust-toolchain.toml` and installed automatically on first build), Node.js 22 (see `.nvmrc`), and the [Tauri platform prerequisites](https://tauri.app/start/prerequisites/) for your OS. See [CONTRIBUTING.md](CONTRIBUTING.md#development-setup) for OS-specific details.

```bash
git clone https://github.com/learnteqs/conformica.git
cd conformica
npm install
npm run tauri dev      # run the app in development
npm run verify         # the full check suite (lint, tests, build) — same as CI
npm run tauri build    # produce a release binary
```

## Contributing

Contributions are very welcome — see [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md). Good first areas: testing against real-world packages and filing the ones that misbehave.

## License

[MIT](LICENSE) © Learnteq Solutions.

## Acknowledgements

Conformica is a spiritual successor to **RELOAD**, the JISC-funded tool a generation of e-learning developers relied on. It stands on the shoulders of [`scorm-again`](https://github.com/jcputney/scorm-again) for the SCORM runtime, and the broader ADL and e-learning standards community whose specifications make conformance testing possible.
