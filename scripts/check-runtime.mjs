// Guards against drift between the scorm-again npm dependency (used by the
// capture tests/types) and the copy vendored into the binary at
// src-tauri/runtime/scorm-again.min.js (served to the content frame). Run by
// `npm run verify`. Cross-platform (no `cmp`), so it works on the CI OS matrix.
import { readFileSync } from "node:fs";

const dep = "node_modules/scorm-again/dist/esm/scorm-again.min.js";
const vendored = "src-tauri/runtime/scorm-again.min.js";

// The vendored copy has its trailing `//# sourceMappingURL` comment stripped (the
// .map isn't served, so devtools would 404 on it). Compare the code regardless,
// so the drift guard checks the actual bundle, not that one comment line.
function code(path) {
  const buf = readFileSync(path);
  const idx = buf.lastIndexOf("//# sourceMappingURL");
  if (idx < 0) return buf;
  const end = buf[idx - 1] === 0x0a ? idx - 1 : idx;
  return buf.subarray(0, end);
}

if (Buffer.compare(code(dep), code(vendored)) !== 0) {
  console.error(
    `${vendored} is out of sync with the scorm-again dependency.\n` +
      `Regenerate it:\n  npm run vendor:scorm-again`,
  );
  process.exit(1);
}
