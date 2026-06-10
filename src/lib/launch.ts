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

/** A launchable unit plus the manifest-derived CMI-init values (from Rust). */
export interface LaunchTarget {
  url: string;
  mastery_score?: string;
  data_from_lms?: string;
}

/** The simulated learner identity fed into the CMI at launch (FR-LCH-05). */
export interface Learner {
  id: string;
  name: string;
}

/** The initial simulated learner; the inspector's learner editor lets the user
 * change it between sessions (FR-LCH-05). */
export const DEFAULT_LEARNER: Learner = {
  id: "conformica-learner",
  name: "Conformica Learner",
};

/**
 * URL of the content-frame wrapper (`/__conformica__/host.html`) that hosts
 * scorm-again and nests the SCO. The SCO is passed as a root-relative `sco`
 * param so the wrapper resolves it against the package root; the learner and the
 * manifest's launch_data / mastery_score seed the initial CMI (S12-05/S20-05).
 * `entry` is the attempt mode (SES-05): `"ab-initio"` for a fresh attempt or
 * `"resume"` after a suspend. It rides the URL (it's tiny); the larger
 * `suspend_data` is delivered by the wrapper's postMessage handshake, not here.
 * `token` is a per-launch id the wrapper echoes in that handshake, so the reply
 * carries this launch's data even if a rapid relaunch moved on.
 */
export function hostUrl(
  origin: string,
  target: LaunchTarget,
  version: "12" | "2004",
  learner: Learner,
  entry: string,
  token: string,
): string {
  const params = new URLSearchParams({
    sco: `/${target.url.replace(/^\/+/, "")}`,
    version,
    learnerId: learner.id,
    learnerName: learner.name,
    entry,
    token,
  });
  if (target.data_from_lms != null) params.set("launchData", target.data_from_lms);
  if (target.mastery_score != null) params.set("masteryScore", target.mastery_score);
  return `${origin}/__conformica__/host.html?${params.toString()}`;
}
