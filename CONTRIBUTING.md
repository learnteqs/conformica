# Contributing to Conformica

Thanks for your interest in helping. Conformica is an open-source, local-first conformance lab for e-learning content, and it gets better the more real-world packages and perspectives it sees. This guide explains how to get set up and what we expect from contributions.

By participating you agree to abide by our [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to contribute

- **Test against real packages.** The single most valuable thing early on: run your own SCORM/xAPI/cmi5/AICC packages through Conformica and file issues for anything it gets wrong. Conformance tools are only as good as the messy real-world content they've seen.
- **Report bugs and spec gaps.** Open an issue with a minimal reproducing package (or a description of one) and what you expected versus what happened.
- **Improve docs.** Clearer setup steps, architecture notes, and examples are always welcome.
- **Write code.** Pick up an issue — especially ones labelled `good first issue` — and open a pull request.

## Development setup

> Provisional until the project scaffold lands; expect refinements.

Prerequisites:

- A [Rust toolchain](https://rustup.rs) (stable).
- Node.js (current LTS).
- The [Tauri platform prerequisites](https://tauri.app/start/prerequisites/) for your operating system (webview and build dependencies).

Then:

```bash
git clone https://github.com/learnteqs/conformica.git
cd conformica
npm install
npm run tauri dev
```

## Project layout

- **Rust backend** — the Tauri shell (kept thin), the in-process axum server, package ingestion, manifest validation, the conformance rule engine, and the canonical session store.
- **Frontend** — React + TypeScript inspector UI in the webview.
- **`docs/`** — the pitch and the Phase 1 architecture, including how IPC and HTTP each get used.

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
- Make sure the build, tests, and linters pass before requesting review (`cargo test`, `cargo clippy`, and the frontend test/lint scripts).
- Add or update tests for behaviour you change — especially conformance behaviour, with fixtures where relevant.

Reviews are done by maintainers as time allows; please be patient and responsive to feedback. Maintainers may ask for changes to keep things consistent with the architecture and the principles above.

## Licensing of contributions

Conformica is MIT-licensed. By submitting a contribution, you agree that your work is licensed under the project's [MIT License](LICENSE) and that you have the right to contribute it.

## Questions

Open an issue with the `question` label, or start a discussion. We'd rather you ask early than guess.
