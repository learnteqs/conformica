/**
 * Build the absolute content-iframe URL for a package-relative launch path.
 *
 * `origin` comes from the `content_origin` IPC command and is platform-specific
 * (`content://localhost`, or `http://content.localhost` on Windows). The launch
 * path is the manifest-derived relative URL (e.g. `index.html`, `sub/a.html?p=1`).
 */
export function contentUrl(origin: string, launchPath: string): string {
  const clean = launchPath.replace(/^\/+/, "");
  return `${origin}/${clean}`;
}

/**
 * URL of the content-frame wrapper (`/__conformica__/host.html`) that hosts
 * scorm-again and nests the SCO. The SCO is passed as a root-relative `sco`
 * param so the wrapper resolves it against the package root, not the reserved
 * runtime path.
 */
export function hostUrl(
  origin: string,
  launchPath: string,
  version: "12" | "2004",
): string {
  const sco = `/${launchPath.replace(/^\/+/, "")}`;
  return `${origin}/__conformica__/host.html?sco=${encodeURIComponent(sco)}&version=${version}`;
}
