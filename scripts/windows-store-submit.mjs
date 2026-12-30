// Sends an update of Conformica to the Microsoft Store, with Microsoft's Store
// submission API (https://learn.microsoft.com/windows/uwp/monetize/manage-app-submissions):
//
//   node scripts/windows-store-submit.mjs <version> <package.msix> <package.zip>
//
// The zip holds the .msix at its top level; that is how the API takes files. Set
// CHECK_ONLY=true to sign in and look at the app without changing anything.
//
// Run by .github/workflows/windows-store.yml in a job of its own, because it holds the
// credentials. It uses nothing but Node, so no third-party code sees them.
//
// A new submission starts as Microsoft's copy of the published one. This changes three
// things in it: the package, "What's new" (the changelog's opening lines for the version)
// and the description (from packaging/windows-store/listing.md). Everything else stays.
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";

const API = "https://manage.devcenter.microsoft.com";
const CREDENTIALS = {
  tenantId: "MICROSOFT_STORE_TENANT_ID",
  clientId: "MICROSOFT_STORE_CLIENT_ID",
  clientSecret: "MICROSOFT_STORE_CLIENT_SECRET",
};
const VERSION = /^[1-9]\d*\.\d+\.\d+$/;
const RELEASES = "https://github.com/learnteqs/conformica/releases/tag";

/**
 * The credentials, or null when none of them is set up yet. Some but not all is a mistake.
 * @param {Record<string, string|undefined>} env
 */
export function credentials(env) {
  const missing = Object.values(CREDENTIALS).filter((name) => !env[name]);
  if (missing.length === Object.keys(CREDENTIALS).length) return null;
  if (missing.length) throw new Error(`These secrets are missing: ${missing.join(", ")}.`);
  return Object.fromEntries(Object.entries(CREDENTIALS).map(([key, name]) => [key, env[name].trim()]));
}

/** "What's new in this version": the changelog's opening paragraph for it, as plain text. */
export function releaseNotes(changelog, version) {
  const text = changelog.replaceAll("\r\n", "\n");
  const start = text.indexOf(`\n## [${version}]`);
  if (start < 0) throw new Error(`CHANGELOG.md has no section for ${version}.`);
  const intro = text.slice(text.indexOf("\n", start + 1)).trimStart().split(/\n\s*\n/, 1)[0];
  if (!intro || /^[#-]/.test(intro)) throw new Error(`The changelog section for ${version} has no opening paragraph.`);
  const plain = intro.replace(/\s*\n\s*/g, " ").replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/\*\*|`/g, "");
  const notes = `${plain}\n\nAll changes: ${RELEASES}/v${version}`;
  if (notes.length > 1500) throw new Error(`"What's new" for ${version} is ${notes.length} characters; the Store takes 1500.`);
  return notes;
}

/** The Store description: the quoted block under **Description** in listing.md. */
export function description(listing) {
  const lines = listing.split(/\r?\n/);
  const heading = lines.findIndex((l) => l.startsWith("**Description**"));
  const first = lines.findIndex((l, i) => heading >= 0 && i > heading && l.startsWith(">"));
  if (first < 0) throw new Error("listing.md has no description.");
  const rest = lines.slice(first);
  const end = rest.findIndex((l) => !l.startsWith(">"));
  const text = rest.slice(0, end < 0 ? undefined : end).map((l) => l.replace(/^> ?/, "")).join("\n").trim();
  if (text.length > 10000) throw new Error(`The description is ${text.length} characters; the Store takes 10000.`);
  return text;
}

/** Whether version a ("1.0.3") is higher than b ("1.0.2.0"). */
export function isHigher(a, b) {
  const [x, y] = [a, b].map((v) => v.split(".").map(Number));
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > (y[i] ?? 0);
  return false;
}

/** Microsoft's copy of the published submission, with this version's changes in it. */
export function updated(submission, { fileName, notes, text }) {
  const language = Object.keys(submission.listings).find((l) => l.toLowerCase() === "en-us");
  if (!language) throw new Error("The app has no English (United States) listing.");
  const { baseListing } = submission.listings[language];
  return {
    ...submission,
    targetPublishMode: "Immediate",
    listings: {
      ...submission.listings,
      [language]: {
        ...submission.listings[language],
        baseListing: { ...baseListing, description: text, releaseNotes: notes },
      },
    },
    applicationPackages: [
      ...submission.applicationPackages.map((p) => ({ ...p, fileStatus: "PendingDelete" })),
      // The last two only matter for Windows 8, but the API wants them.
      { fileName, fileStatus: "PendingUpload", minimumDirectXVersion: "None", minimumSystemRam: "None" },
    ],
  };
}

/** Signs in and returns a function that calls the API for one app. */
async function signIn({ tenantId, clientId, clientSecret }, storeId, fetch) {
  const res = await fetch(`https://login.microsoftonline.com/${tenantId}/oauth2/token`, {
    method: "POST",
    body: new URLSearchParams({
      grant_type: "client_credentials",
      client_id: clientId,
      client_secret: clientSecret,
      resource: API,
    }),
  });
  const answer = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(`Microsoft refused the sign-in (${res.status}): ${answer.error_description ?? "no reason given"}`);

  return async (method, path, body) => {
    const reply = await fetch(`${API}/v1.0/my/applications/${storeId}${path}`, {
      method,
      headers: {
        Authorization: `Bearer ${answer.access_token}`,
        "User-Agent": "conformica-release",
        ...(body && { "Content-Type": "application/json; charset=utf-8" }),
      },
      body: body && JSON.stringify(body),
    });
    const text = await reply.text();
    if (!reply.ok) throw new Error(`${method} ${path || "the app"} answered ${reply.status}: ${text.slice(0, 1000)}`);
    return text ? JSON.parse(text) : null;
  };
}

/**
 * Sends the update, or only looks when `checkOnly` is set.
 * @returns {Promise<string>} what happened, in a sentence
 */
export async function submit({
  account,
  storeId,
  version,
  fileName,
  zip,
  notes,
  text,
  checkOnly,
  fetch = globalThis.fetch,
  log = console.log,
  wait = (ms) => new Promise((done) => setTimeout(done, ms)),
}) {
  const api = await signIn(account, storeId, fetch);
  const app = await api("GET", "");
  const published = app.lastPublishedApplicationSubmission;
  if (!published) throw new Error("The app is not live in the Store yet, so the API can't update it.");
  const { applicationPackages } = await api("GET", `/submissions/${published.id}`);
  const versions = applicationPackages.map((p) => p.version);
  log(`Signed in. ${app.primaryName} in the Store: ${versions.join(", ")}.`);

  const pending = app.pendingApplicationSubmission;
  const inTheWay =
    pending &&
    "Partner Center already holds an update that isn't live yet. If it is with Microsoft for certification, " +
      "wait for it. If it is a draft, submit it or delete it there. Then run this again.";
  if (checkOnly) return `Nothing was sent: this run only checked the connection. ${inTheWay ?? "The way is free for an update."}`;
  if (versions.some((v) => !isHigher(version, v))) return `Nothing was sent: the Store already has ${versions.join(", ")}.`;
  if (inTheWay) throw new Error(inTheWay);

  const submission = await api("POST", "/submissions");
  const path = `/submissions/${submission.id}`;
  // A half-made submission would block the next run, so take back what this one made.
  const takeBack = () => api("DELETE", path).catch((e) => log(`::warning::Could not delete the unfinished submission: ${e.message}`));
  try {
    await api("PUT", path, updated(submission, { fileName, notes, text }));
    // The address holds its own access key, so it must never reach the log.
    const upload = await fetch(submission.fileUploadUrl.replaceAll("+", "%2B"), {
      method: "PUT",
      headers: { "x-ms-blob-type": "BlockBlob" },
      body: zip,
    });
    if (!upload.ok) throw new Error(`Uploading the package failed (${upload.status}).`);
    await api("POST", `${path}/commit`);
  } catch (e) {
    await takeBack();
    throw e;
  }

  log("Uploaded. Microsoft is checking the files.");
  for (let minute = 0; minute < 20; minute++) {
    await wait(60_000);
    // It is committed now, so a hiccup while asking is no reason to stop.
    const state = await api("GET", `${path}/status`).catch((e) => log(`Asking again: ${e.message}`));
    if (!state || state.status === "CommitStarted") continue;
    const { errors = [], warnings = [] } = state.statusDetails ?? {};
    for (const w of warnings) log(`::warning::${w.code}: ${w.details}`);
    if (/Failed$|^Canceled$/.test(state.status)) {
      await takeBack();
      throw new Error(`Microsoft refused the update (${state.status}). ${errors.map((x) => `${x.code}: ${x.details}`).join(" ")}`);
    }
    return `${version} is with Microsoft for certification (${state.status}). It goes live by itself once it passes.`;
  }
  return `${version} was sent, but Microsoft is still checking the files. See Partner Center for the result.`;
}

async function main([version, msix, zip]) {
  if (!VERSION.test(version ?? "") || !msix || !zip) {
    throw new Error("Usage: node scripts/windows-store-submit.mjs <version, e.g. 1.0.3> <package.msix> <package.zip>");
  }
  const account = credentials(process.env);
  if (!account) {
    console.log("::notice::Nothing was sent to the Microsoft Store: its secrets aren't set up yet. See packaging/windows-store/README.md.");
    return;
  }
  const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
  const notes = releaseNotes(read("CHANGELOG.md"), version);
  const text = description(read("packaging/windows-store/listing.md"));
  console.log(`What's new in this version:\n\n${notes}\n`);
  const result = await submit({
    account,
    storeId: process.env.STORE_ID,
    version,
    fileName: basename(msix),
    zip: readFileSync(zip),
    notes,
    text,
    checkOnly: process.env.CHECK_ONLY === "true",
  });
  console.log(`::notice::${result}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch((e) => {
    console.error(`::error::${e.message}`);
    process.exit(1);
  });
}
