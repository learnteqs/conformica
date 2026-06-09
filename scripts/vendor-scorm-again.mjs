// Regenerate the vendored scorm-again bundle from node_modules, stripping the
// trailing `//# sourceMappingURL` comment (the .map isn't served, so devtools
// would 404 on it). Run after a scorm-again version bump: `npm run vendor:scorm-again`.
import { readFileSync, writeFileSync } from "node:fs";

const dep = "node_modules/scorm-again/dist/esm/scorm-again.min.js";
const vendored = "src-tauri/runtime/scorm-again.min.js";

let buf = readFileSync(dep);
const idx = buf.lastIndexOf("//# sourceMappingURL");
if (idx >= 0) buf = buf.subarray(0, buf[idx - 1] === 0x0a ? idx - 1 : idx);
writeFileSync(vendored, buf);
console.log(`vendored ${vendored} (${buf.length} bytes, sourceMappingURL stripped)`);
