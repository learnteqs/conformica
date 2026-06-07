# Fixtures

Hand-rolled conformance fixtures, committed to the repo and run in CI.

## Rules

- **Hand-rolled only.** Every fixture here is authored by Conformica and MIT-licensed. Real authoring-tool / ADL output is **never committed** (licensing — see the sprint plan's checkpoint 3); keep those in a gitignored `fixtures-local/` for manual checkpoints.
- **One concern per fixture.** A fixture exists to make a specific rule or behaviour pass or fail. Per `NFR-07`, each conformance *rule* ships a passing and a failing fixture.
- **Directories, not zips.** Fixtures live as plain directories under `fixtures/<spec>/<name>/`. The test harness zips them at test time (`build_fixture_zip` in `src-tauri/src/testsupport.rs`), so the source stays diffable and zip details (compression, ordering) are produced deterministically.

## Layout

```
fixtures/
  scorm12/
    minimal/        # smallest valid SCORM 1.2 package (one SCO)
  scorm2004/        # (added in later sprints)
  ...
```

Add new fixtures as directories; reference them by relative path, e.g. `build_fixture_zip("scorm12/minimal")`.
