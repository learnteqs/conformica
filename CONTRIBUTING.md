# Contributing to Conformica

Thanks for your interest in helping. Conformica is an open-source, local-first conformance lab for e-learning content, and it gets better the more real-world packages and perspectives it sees. This guide explains how to get set up and what we expect from contributions.

By participating you agree to abide by our [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to contribute

- **Test against real packages.** The single most valuable thing early on: run your own SCORM/xAPI/cmi5/AICC packages through Conformica and file issues for anything it gets wrong. Conformance tools are only as good as the messy real-world content they've seen.
- **Report bugs and spec gaps.** Open an issue with a minimal reproducing package (or a description of one) and what you expected versus what happened.
- **Improve docs.** Clearer setup steps, architecture notes, and examples are always welcome.
- **Write code.** Pick up an issue — especially ones labelled `good first issue` — and open a pull request.

## Development setup

Prerequisites:

- **Rust** via [rustup](https://rustup.rs). You don't pick a version — `rust-toolchain.toml` pins it, and rustup installs the matching toolchain (with `clippy` and `rustfmt`) automatically on your first `cargo` command.
- **Node.js 24** (see `.nvmrc`) and npm.
- The [Tauri platform prerequisites](https://tauri.app/start/prerequisites/) for your OS:
  - **macOS** — Xcode Command Line Tools (`xcode-select --install`).
  - **Linux** — WebKitGTK and related build dependencies; the authoritative, CI-tested list is the `apt-get` step in [`.github/workflows/verify.yml`](.github/workflows/verify.yml).
  - **Windows** — WebView2 (preinstalled on Windows 10/11).

Then:

```bash
git clone https://github.com/learnteqs/conformica.git
cd conformica
npm install

npm run tauri dev   # run the app in development
npm run verify      # run the full check suite (identical to CI — see "Pull requests")
```

## Project layout

- **`src-tauri/`** — the Rust backend: a thin Tauri shell (`src/lib.rs`) plus well-typed modules — `ingest`, `manifest`, `session`, `rules`, `report`, and `server` (the in-process axum loopback server). Rust owns all canonical session state and conformance verdicts.
- **`src/`** — the React + TypeScript inspector UI (the webview).
- **`fixtures/`** — hand-rolled, MIT-licensed conformance fixtures, zipped at test time; see `fixtures/README.md`. Real-world packages are never committed.
- **`docs/`** — the pitch, the Phase 1 architecture, the FSD, the sprint plan, and `decisions.md` (the ADR log).
- **`site/`** — the project website: plain HTML and CSS, no build step. Open `site/index.html` in a browser to preview it; a merge to `main` that touches it publishes it to GitHub Pages.

Read `CLAUDE.md` and `docs/conformica-architecture-phase1.md` before larger changes; they explain the decisions a new contributor would otherwise have to reverse-engineer.

## How we work

These principles keep the codebase honest and reviewable. They bias toward caution over speed; for trivial changes, use judgment.

- **Spec fidelity is paramount.** This tool's entire value is telling people the truth about conformance. Never guess at spec behaviour — if you're unsure how a spec should respond, find the authoritative source or ask in the issue before coding. A plausible-looking wrong answer is worse than no answer here.
- **Think before coding.** State assumptions; if a task has multiple readings, raise them rather than picking one silently. If there's a simpler approach, say so.
- **Simplicity first.** Write the minimum that solves the problem. No speculative abstractions, no configurability nobody asked for, no error handling for impossible cases. If 200 lines could be 50, rewrite it.
- **Surgical changes.** Touch only what the task needs. Don't refactor or re-style adjacent working code; match the existing style. Every changed line should trace to the issue you're solving.
- **Goal-driven.** Turn the task into a verifiable goal and prove it. For conformance logic, that means a passing test against a real spec fixture — not "looks right."

Please also respect the scope guardrails: Conformica is a tester/inspector, **not** an authoring tool, a full LMS, or a hosted service. Proposals that drift into those areas will be declined, however good — they're how projects like this lose focus and die.

## Pull requests

- Branch from `main`; use a short descriptive branch name (e.g. `fix/sco-discovery`, `feat/aicc-listener`).
- Keep PRs small and focused on one change. Several small PRs are easier to review and merge than one large one.
- Reference the issue your PR addresses.
- Write clear commit messages ([Conventional Commits](https://www.conventionalcommits.org) style is encouraged but not required).
- Make sure `npm run verify` passes before requesting review — it runs exactly what CI runs: `tsc`, ESLint, Vitest, the frontend build, then `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test`.
- Add or update tests for behaviour you change — especially conformance behaviour, with fixtures where relevant.

Reviews are done by maintainers as time allows; please be patient and responsive to feedback. Maintainers may ask for changes to keep things consistent with the architecture and the principles above.

## Licensing of contributions

Conformica is MIT-licensed. By submitting a contribution, you agree that your work is licensed under the project's [MIT License](LICENSE) and that you have the right to contribute it.

## Questions

Open an issue with the `question` label, or start a discussion. We'd rather you ask early than guess.
