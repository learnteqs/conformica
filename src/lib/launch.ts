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
