// Guards against drift between the scorm-again npm dependency (used by the
// capture tests/types) and the copy vendored into the binary at
// src-tauri/runtime/scorm-again.min.js (served to the content frame). Run by
// `npm run verify`. Cross-platform (no `cmp`), so it works on the CI OS matrix.
import { readFileSync } from "node:fs";

const dep = "node_modules/scorm-again/dist/esm/scorm-again.min.js";
const vendored = "src-tauri/runtime/scorm-again.min.js";

if (Buffer.compare(readFileSync(dep), readFileSync(vendored)) !== 0) {
  console.error(
    `${vendored} is out of sync with the scorm-again dependency.\n` +
      `Regenerate it:\n  cp ${dep} ${vendored}`,
  );
  process.exit(1);
}
