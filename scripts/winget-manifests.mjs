// Fills the templates in packaging/winget/ in for one published release:
//
//   node scripts/winget-manifests.mjs <version> <output-folder>
//
// It downloads that release's Windows setup .exe, checks it against the checksum
// GitHub records for it, and writes the three files that winget needs to
//   <output-folder>/Learnteq/Conformica/<version>/
// which is the path they have below manifests/l/ in microsoft/winget-pkgs.
// GITHUB_TOKEN is optional and only raises GitHub's request limit.
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const TEMPLATES = new URL("../packaging/winget/", import.meta.url);
const VERSION = /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/;

/**
 * What the templates need to know about a release.
 * @param {string} version
 * @param {{tag_name: string, draft: boolean, published_at: string|null, assets: {name: string, browser_download_url: string, digest?: string|null}[]}} release
 * @param {string} sha256 of the downloaded installer
 */
export function values(version, release, sha256) {
  if (release.draft || !release.published_at) throw new Error(`${release.tag_name} is not published yet.`);
  const asset = setupExe(version, release);
  if (asset.digest && asset.digest !== `sha256:${sha256}`) {
    throw new Error(`Checksum mismatch for ${asset.name}: downloaded ${sha256}, GitHub says ${asset.digest}.`);
  }
  return {
    VERSION: version,
    DATE: release.published_at.slice(0, 10),
    URL: asset.browser_download_url,
    SHA256: sha256.toUpperCase(),
  };
}

export function setupExe(version, release) {
  const name = `Conformica_${version}_x64-setup.exe`;
  const asset = release.assets.find((a) => a.name === name);
  if (!asset) throw new Error(`Release ${release.tag_name} has no ${name}.`);
  return asset;
}

export function fill(template, vars) {
  return template.replace(/\{\{(\w+)\}\}/g, (_, key) => {
    if (!(key in vars)) throw new Error(`Unknown placeholder {{${key}}}.`);
    return vars[key];
  });
}

async function get(url, headers = {}) {
  const res = await fetch(url, { headers });
  if (!res.ok) throw new Error(`${url} answered ${res.status}.`);
  return res;
}

async function main([version, out]) {
  if (!VERSION.test(version ?? "") || !out) {
    throw new Error("Usage: node scripts/winget-manifests.mjs <version, e.g. 1.0.0> <output-folder>");
  }
  const token = process.env.GITHUB_TOKEN;
  const api = `https://api.github.com/repos/learnteqs/conformica/releases/tags/v${version}`;
  const release = await (await get(api, token ? { authorization: `Bearer ${token}` } : {})).json();
  const installer = await (await get(setupExe(version, release).browser_download_url)).arrayBuffer();
  const vars = values(version, release, createHash("sha256").update(Buffer.from(installer)).digest("hex"));

  const folder = join(out, "Learnteq", "Conformica", version);
  mkdirSync(folder, { recursive: true });
  for (const file of readdirSync(TEMPLATES).filter((f) => f.endsWith(".yaml"))) {
    // winget-pkgs keeps LF line endings, whatever this checkout uses.
    const template = readFileSync(new URL(file, TEMPLATES), "utf8").replace(/\r\n/g, "\n");
    writeFileSync(join(folder, file), fill(template, vars));
  }
  console.log(folder);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main(process.argv.slice(2)).catch((err) => {
    console.error(err.message);
    process.exit(1);
  });
}
