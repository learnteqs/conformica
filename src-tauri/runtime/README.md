# Conformica content-frame runtime

These assets are served by the Rust content handler from the reserved
`/__conformica__/` path on the **content** origin (not the package). They are
Conformica's LMS-side runtime, kept out of the package's reach.

- **`host.html`** — the wrapper document (FR-LCH-02 topology / Sprint-4 spike). It
  instantiates the real `scorm-again` `API`/`API_1484_11` on its own window, wraps
  the eight methods to capture every call, nests the SCO in a same-origin child
  iframe, and `postMessage`s captured calls up to the inspector. The capture logic
  mirrors `src/lib/capture.ts` (which is unit-tested against `scorm-again`).
- **`scorm-again.min.js`** — a **vendored** copy of
  `node_modules/scorm-again/dist/esm/scorm-again.min.js` (the self-contained ESM
  bundle), embedded into the binary via `include_bytes!`. Vendored so the Rust
  build is self-sufficient. **Regenerate on every `scorm-again` bump** to keep it
  in lockstep with the npm dependency used by the tests/types:

  ```
  npm run vendor:scorm-again
  ```

  (This copies the ESM bundle and strips its trailing `//# sourceMappingURL`
  comment, since the `.map` isn't served — devtools would otherwise 404 on it.)
  Current version: see `scorm-again` in `package.json` (MIT-licensed).
