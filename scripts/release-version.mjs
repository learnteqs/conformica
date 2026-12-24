// Works out the version and tag of a release build, and stamps that version into
// the app before it is built, so no version-bump PR is needed per build.
//
//   node scripts/release-version.mjs plan            (in Actions: writes $GITHUB_OUTPUT)
//   node scripts/release-version.mjs stamp <version> <msi-version>
//   node scripts/release-version.mjs guard           (in each OS job, before the build)
//
// `plan` on a manual run takes the VERSION (e.g. 0.1.0) and STAGE (alpha, beta or
// release) inputs. A pre-release stage gets the next free build number for that
// version and stage: v0.1.0-alpha.3 after v0.1.0-alpha.2. "Used" means a tag OR a
// release with that tag name exists, drafts included (a draft has no tag until it
// is published), so no number is ever reused while its draft or tag exists.
// Stage `release` gives plain v0.1.0 and fails if that is already used. Re-running
// a run keeps its number: each release body carries a marker with the run id, and
// a run that finds its own marker on a draft takes that draft's tag.
//
// `plan` on a tag push takes the pushed tag as the version, and builds nothing when
// a release already exists for it (publishing a draft creates its tag; that push
// must not rebuild and replace the published files).
//
// `guard` runs in each OS job just before it builds and uploads. "Re-run failed
// jobs" reuses the plan job's old result without checking again, and by then the
// tag's release may be another run's draft or published. So the upload goes ahead
// only if no release has the tag yet, or it is a draft that this run made.
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";

const CORE = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const PUSHED_TAG = /^v((0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*))(-[0-9A-Za-z.-]+)?$/;
export const STAGES = ["alpha", "beta", "release"];

export const runMarker = (runId) => `<!-- release-run: ${runId} -->`;
const ownDraft = (release, runId) => release.draft && (release.body ?? "").includes(runMarker(runId));

/**
 * Before an OS job uploads: throw unless the tag has no release yet or only this run's draft.
 * @param {{tag: string, releases: {tag_name: string, draft: boolean, body?: string|null}[], runId: string}} p
 */
export function guard({ tag, releases, runId }) {
  for (const r of releases.filter((r) => r.tag_name === tag)) {
    if (!r.draft) throw new Error(`${tag} is already published, so this run won't upload to it. Start a new run.`);
    if (!ownDraft(r, runId)) throw new Error(`The draft for ${tag} was made by another run, so this run won't upload to it. Start a new run.`);
  }
}

/**
 * Decide what a release run builds.
 * @param {object} p
 * @param {"workflow_dispatch"|"push"} p.event
 * @param {string} [p.version]   manual run: X.Y.Z
 * @param {string} [p.stage]     manual run: alpha | beta | release
 * @param {string} [p.prerelease] manual run: "true" | "false"
 * @param {string} [p.pushedTag] tag push: the tag name
 * @param {string[]} p.tags      every tag name in the repository
 * @param {{tag_name: string, draft: boolean, body?: string|null}[]} p.releases every release, drafts included
 * @param {string} p.runId
 */
export function plan({ event, version, stage, prerelease, pushedTag, tags, releases, runId }) {
  if (event === "push") {
    const m = PUSHED_TAG.exec(pushedTag ?? "");
    if (!m) throw new Error(`Tag "${pushedTag}" is not vX.Y.Z or vX.Y.Z-<pre-release>.`);
    // A re-run of this same tag-push run may build again into its own draft.
    const build = releases.every((r) => r.tag_name !== pushedTag || ownDraft(r, runId));
    return { build, tag: pushedTag, version: pushedTag.slice(1), msiVersion: m[1], prerelease: Boolean(m[5]) };
  }

  if (!CORE.test(version ?? "")) throw new Error(`Version "${version}" must be three numbers, like 0.1.0.`);
  if (!STAGES.includes(stage)) throw new Error(`Stage "${stage}" must be one of ${STAGES.join(", ")}.`);
  if (prerelease !== "true" && prerelease !== "false") throw new Error(`prerelease must be "true" or "false".`);
  // Alpha and beta are always pre-releases, whatever the box says, so GitHub can
  // never mark one as the latest release. The box only matters for stage release.
  const isPrerelease = stage !== "release" || prerelease === "true";

  const result = (tag) => ({ build: true, tag, version: tag.slice(1), msiVersion: version, prerelease: isPrerelease });

  // A re-run of this same run (attempt 2+) keeps the tag its first attempt drafted.
  const own = releases.find((r) => (r.body ?? "").includes(runMarker(runId)));
  if (own) {
    if (!own.draft) throw new Error(`This run's release ${own.tag_name} is already published. Start a new run.`);
    return result(own.tag_name);
  }

  const used = new Set([...tags, ...releases.map((r) => r.tag_name)]);
  if (stage === "release") {
    const tag = `v${version}`;
    if (used.has(tag)) throw new Error(`${tag} already has a tag or a release, so it can't be built again.`);
    return result(tag);
  }

  const prefix = `v${version}-${stage}.`;
  let last = 0;
  for (const name of used) {
    if (!name.startsWith(prefix)) continue;
    const n = name.slice(prefix.length);
    if (/^(0|[1-9]\d*)$/.test(n)) last = Math.max(last, Number(n));
  }
  return result(`${prefix}${last + 1}`);
}

/** Replace exactly one match of `re` in `text`, or throw. */
function replaceOnce(text, re, replacement, what) {
  const matches = text.match(new RegExp(re.source, re.flags.includes("g") ? re.flags : re.flags + "g"));
  if (!matches || matches.length !== 1) throw new Error(`Expected one ${what}, found ${matches ? matches.length : 0}.`);
  return text.replace(re, replacement);
}

/**
 * The version stamps, as pure text edits on each file's contents, so formatting is kept.
 * They accept CRLF line endings too: a Windows runner may check the files out that way.
 * Keys are repository paths.
 */
export const STAMPS = {
  "package.json": (t, v) => replaceOnce(t, /^(  "version": ")[^"]*(")/m, `$1${v}$2`, "top-level version in package.json"),
  "package-lock.json": (t, v) =>
    replaceOnce(
      replaceOnce(t, /^(  "version": ")[^"]*(")/m, `$1${v}$2`, "top-level version in package-lock.json"),
      /^(    "": \{\r?\n      "name": "conformica",\r?\n      "version": ")[^"]*(")/m,
      `$1${v}$2`,
      'packages[""] version in package-lock.json',
    ),
  "src-tauri/Cargo.toml": (t, v) => replaceOnce(t, /^(version = ")[^"]*(")/m, `$1${v}$2`, "package version in Cargo.toml"),
  "src-tauri/Cargo.lock": (t, v) =>
    replaceOnce(t, /^(name = "conformica"\r?\nversion = ")[^"]*(")/m, `$1${v}$2`, "conformica entry in Cargo.lock"),
  "src-tauri/tauri.conf.json": (t, v, msi) =>
    replaceOnce(
      replaceOnce(t, /^(  "version": ")[^"]*(")/m, `$1${v}$2`, "top-level version in tauri.conf.json"),
      /("wix": \{\s*"version": ")[^"]*(")/,
      `$1${msi}$2`,
      "wix version in tauri.conf.json",
    ),
};

async function listAll(path) {
  const api = process.env.GITHUB_API_URL || "https://api.github.com";
  const out = [];
  for (let page = 1; ; page++) {
    const res = await fetch(`${api}/repos/${process.env.GITHUB_REPOSITORY}/${path}?per_page=100&page=${page}`, {
      headers: {
        Accept: "application/vnd.github+json",
        Authorization: `Bearer ${process.env.GH_TOKEN}`,
        "User-Agent": "conformica-release",
      },
    });
    if (!res.ok) throw new Error(`GET ${path} page ${page}: ${res.status} ${await res.text()}`);
    const items = await res.json();
    out.push(...items);
    if (items.length < 100) return out;
  }
}

async function main() {
  const [cmd, ...args] = process.argv.slice(2);
  if (cmd === "stamp") {
    const [version, msiVersion] = args;
    if (!version || !CORE.test(msiVersion ?? "")) throw new Error("usage: stamp <version> <X.Y.Z msi version>");
    for (const [path, stamp] of Object.entries(STAMPS)) {
      writeFileSync(path, stamp(readFileSync(path, "utf8"), version, msiVersion));
    }
    console.log(`Stamped version ${version} (MSI ${msiVersion}).`);
    return;
  }
  if (cmd === "guard") {
    guard({ tag: process.env.TAG, releases: await listAll("releases"), runId: process.env.GITHUB_RUN_ID });
    console.log(`No published release or other run's draft has ${process.env.TAG}.`);
    return;
  }
  if (cmd === "plan") {
    const env = process.env;
    const [tags, releases] = await Promise.all([listAll("tags"), listAll("releases")]);
    const p = plan({
      event: env.GITHUB_EVENT_NAME,
      version: env.VERSION?.trim(),
      stage: env.STAGE,
      prerelease: env.PRERELEASE,
      pushedTag: env.GITHUB_REF_NAME,
      tags: tags.map((t) => t.name),
      releases,
      runId: env.GITHUB_RUN_ID,
    });
    const lines = [
      `build=${p.build}`,
      `tag=${p.tag}`,
      `version=${p.version}`,
      `core_version=${p.msiVersion}`,
      `prerelease=${p.prerelease}`,
    ];
    appendFileSync(env.GITHUB_OUTPUT, lines.join("\n") + "\n");
    console.log(lines.join("\n"));
    if (!p.build) console.log(`::notice::A release for ${p.tag} already exists, so this tag push builds nothing. Its files stay as they are.`);
    return;
  }
  throw new Error("usage: release-version.mjs plan | guard | stamp <version> <msi-version>");
}

if (import.meta.url === `file://${process.argv[1]}` || process.argv[1]?.endsWith("release-version.mjs")) {
  main().catch((e) => {
    console.error(`::error::${e.message}`);
    process.exit(1);
  });
}
