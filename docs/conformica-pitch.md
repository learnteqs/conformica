# Conformica

**A local-first, open-source conformance lab for e-learning content.**
Think Wireshark or Postman, but for learning packages — load any course, watch every conversation it has with the LMS, and get told exactly where it conforms and where it breaks.

An open-source initiative by [Learnteq Solutions](https://learnteq.com).

---

## The problem

If you build, sell, or host e-learning content, at some point you have to answer one question: *will this package actually work, and does it follow the spec?* Today there is no good open way to answer it.

- **RELOAD is dead.** The Java tool a generation of developers relied on is gone — its home domain has lapsed and the binaries are only recoverable from web archives. It was also SCORM-1.2-only and unmaintained for ~15 years.
- **ADL's official test suites** still exist but are aging Java tooling, awkward to run on a modern machine, and cover only parts of the picture.
- **The de facto modern checker is proprietary and cloud-based.** It works well, but you upload your courseware to someone else's servers to use it, and the conformance engine is closed.
- **Free online "viewers"** are closed-source, hosted, and have the same upload-your-content-to-a-stranger problem.

So the people who most need to test conformance — independent developers, instructional designers, LMS vendors, training teams in regulated industries — are stuck choosing between dead tools, clunky tools, or handing their content to a third party.

## The idea

Every e-learning spec is, underneath, just a different way for content to **talk to the LMS**. They differ only in the transport:

| Spec | How content talks to the LMS |
|---|---|
| **SCORM 1.2 / 2004** | Finds a JavaScript API object in the browser window tree; calls `GetValue` / `SetValue` / `Commit` |
| **AICC** | HTTP-POSTs to a CMI server (HACP) |
| **xAPI** | Sends actor–verb–object statements to a Learning Record Store (LRS) over HTTP |
| **cmi5** | xAPI, plus a defined launch (URL + endpoint + auth token + actor) and session rules |

The tool's job is **identical** across all four: intercept that conversation, show every message as it happens, validate it against the spec, and produce a conformance report. That single job, applied to every format, is the product. "Supports SCORM, xAPI, cmi5 and AICC" isn't the pitch — it's the proof.

## What it is

A cross-platform desktop application that:

1. **Ingests any package** — drag in a `.zip`, it detects the format and parses/validates the manifest or course structure.
2. **Launches it in a sandboxed webview** — the content runs exactly as a learner would see it.
3. **Provides the LMS side, locally** — this is the keystone. The app embeds the endpoints the content expects to talk to:
   - a SCORM API adapter injected into the window tree,
   - an AICC HACP listener,
   - a minimal, conformant **xAPI Learning Record Store**,
   - a cmi5 launch orchestrator.
4. **Shows everything live** — a real-time inspector of every API call, every CMI data-model value, every xAPI statement: initialization, score, completion status, suspend data, the lot.
5. **Validates and reports** — flags spec violations as they happen and exports a shareable conformance report.

All of it runs on the user's own machine. **No upload, no cloud account, no server to deploy.**

## Why local-first, and why a desktop app

Testing xAPI or cmi5 normally means standing up an LRS — that's server infrastructure, and it's the reason the existing universal tools are cloud services. By embedding a minimal LRS (and the AICC and SCORM endpoints) directly in the app's native backend, the user double-clicks an icon and instantly has a working, inspectable LRS with **zero deployment**.

That capability is the thing nobody offers in open source today, and it's cleanly possible only in the desktop model:

- **Privacy / data residency** — proprietary content and learner-data scenarios never leave the machine. This matters for regulated industries and for anyone with data-protection obligations (PDPA, GDPR, DPDP, and similar).
- **Zero friction** — no Docker, no config, no LRS to provision. Download and run.
- **Offline** — works on a plane, in a secure facility, anywhere.

Delivered with **Tauri**: small binaries, native performance, a single codebase across Windows, macOS, and Linux, and a Rust backend well-suited to hosting the local endpoints.

## Architecture (in brief)

- **Native (Rust) backend** — hosts the local endpoints: SCORM commit handler, AICC HACP listener, embedded xAPI LRS, cmi5 launch service. Handles package ingestion and manifest validation.
- **Webview** — runs the learner-facing content in a sandbox.
- **Inspector UI** — the live view of all traffic, the data-model browser, and the report exporter.
- **Built on proven open source where it exists** — the SCORM runtime layer leans on the actively maintained, MIT-licensed `scorm-again` rather than reinventing it. We add the layers the ecosystem is missing: package validation, the unified local LMS endpoints, the inspector, and cross-spec conformance reporting.

## Roadmap

Built in sequence so the project ships value early and never over-commits — and the order reflects which specs are actually alive:

**Phase 1 — SCORM 1.2 & 2004.** Largest installed base. The runtime is handled by `scorm-again`, so the work is the inspector UI and the manifest validator. Ships as a useful tool on its own.

**Phase 2 — xAPI & cmi5.** Built together because they share the embedded-LRS infrastructure. Once the local LRS exists, cmi5 is "xAPI plus a launch orchestrator and the cmi5 statement rules."

**Phase 3 — AICC.** Smallest, oldest audience — a legacy spec, effectively end-of-life but still present in older systems. Cheap to add once the HACP listener exists; lowest priority.

## What it is *not*

Scope discipline is what keeps a project like this alive. To be explicit:

- **Not an authoring tool.** It tests and inspects content; it doesn't create it. (That half of the market is crowded and expensive.)
- **Not a full LMS.** It provides just enough of the LMS side to exercise and validate content.
- **Not a hosted service.** It's a tool you run, not a site you log into.

## License & governance

MIT-licensed, to match the surrounding ecosystem and maximize adoption. Maintained as a genuine community project under the Learnteq open-source umbrella — with a real, stated maintenance commitment, because an abandoned tool is worse than no tool. (RELOAD is the cautionary tale this project exists to answer.)

## Why Learnteq

We build LMS infrastructure for a living, so the spec-conformance problem is one we live with daily — and solving it in the open earns more trust with developers than any amount of marketing. A tool the community actually uses, with our name on it, is the best possible introduction to the rest of what we do. And the local-first, your-data-stays-yours posture is one we already hold.

---

### The name

**Conformica** — from *conformance*, which is the tool's whole job: confirming that an e-learning package behaves the way its spec says it should. A coined, distinctive name, deliberately spec-neutral so the project isn't tied to any single format. The positioning still leans on the "Wireshark / Postman for e-learning" metaphor — the name says *what it checks*, the tagline says *how it feels to use*.
