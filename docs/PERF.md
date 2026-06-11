# Performance checks (NFR-04)

The FSD's NFR-04 budgets (Must), on **reference hardware**:

| Metric | Budget | How it's checked |
|---|---|---|
| Cold start | ≤ 3 s | on-device (§ below) |
| 100 MB package ingest + validate | ≤ 5 s | **headless** — `npm run perf` |
| UI interactive during ingestion | (no freeze) | on-device |
| Event path content → store → UI | ≤ 150 ms p95 | on-device |
| 10k-event sessions navigable | (stays responsive) | **headless** (data layer) + on-device (render) |

Two parts: the data-layer costs are measured headlessly; the metrics that depend on
the real window/engine are an on-device measure, run with the release build.

## Headless — `npm run perf`

```bash
npm run perf      # cargo test --release on the #[ignore]d perf tests, prints measured vs budget
```
- **`PERF ingest_100mb <t>s (budget 5s)`** — builds a ~100 MB package and times
  `extract_zip` + `detect_format` + `manifest::parse` (`ingest.rs::perf_ingest_100mb`).
- **`PERF 10k_event_projection <t>s`** — times `runtime::check` + `compute_coverage` +
  `cmi::project` over a 10k-event session (`runtime.rs::perf_10k_event_projection`).

These are `#[ignore]`d so they stay out of the gating suite (heavy I/O / timing
varies by host); they assert only against a **catastrophic**-regression ceiling.
The precise budget is judged from the printed number on reference hardware.

The **correctness** of those data-layer paths at scale *is* gated (deterministic, no
timing): `runtime::ten_k_event_session_projections_are_bounded` and the
`scales to a 10k-event session` case in `src/lib/search.test.ts` (filter / search /
session-list over 10k events) run in `npm run verify`.

> Local reading (dev laptop, far from a constrained reference machine, for sanity):
> ingest_100mb ≈ 0.1 s, 10k_event_projection ≈ 0.002 s — both with large headroom.

## On-device — release build

Build and run the real app (`npm run tauri build`; bundle paths in
[`docs/SMOKE.md`](SMOKE.md)). Use `./scripts/smoke-fixtures.sh` for fixtures, and a
real ~100 MB package for the ingest-responsiveness check.

- **Cold start ≤ 3 s** — from launching the bundle to the empty-state being
  interactive (not the splash). Stopwatch / screen-recording (`open -W` measures the
  app's whole lifetime, not readiness — don't use it); record the median of a few
  cold launches (first launch after a reboot or `purge` is the true cold case).
  - [ ] macOS &nbsp; [ ] Windows &nbsp; [ ] Linux — ≤ 3 s
- **UI interactive during ingestion** — load a large (≥ 100 MB) package; while it
  extracts, confirm the window is **not frozen** (it moves, the loading state
  animates). Ingest runs off the UI thread (`spawn_blocking`), so this should hold.
  - [ ] no freeze during a large ingest
- **Event path ≤ 150 ms p95** — launch a SCO that makes steady API calls; the log /
  data-model / verdict updates should appear **near-instant** (well under 150 ms)
  after each call. A precise p95 needs an instrumented build that diffs the call's
  `timestamp_ms` (stamped in `host.html`) against render time; the eyeball check
  ("no perceptible lag") is the smoke-level pass.
  - [ ] live updates feel instant during a session
- **10k-event session navigable** — drive a long session (or the 10k-event self-test
  if available) and confirm scrolling / filtering / searching the log stays smooth.
  - [ ] log stays responsive at ~10k events

A budget miss here is a release concern for v0.1.0 — record results (or an issue)
alongside the [`SMOKE.md`](SMOKE.md) checkpoints before tagging.
