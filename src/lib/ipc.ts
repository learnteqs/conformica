import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";

// The inspector's way to the app's commands. Rust refuses every command that doesn't
// carry the inspector key (FR-LCH-02a; see src-tauri/src/inspector.rs), so call this
// `invoke`, never Tauri's own.

/** The header Rust checks. Mirrors `KEY_HEADER` in `inspector.rs`. */
export const KEY_HEADER = "x-conformica-inspector";

// Session storage belongs to the inspector's own origin, so a course page can't read
// it. It lets a reloaded inspector carry on: once a package has been opened, Rust no
// longer hands the key out.
const STORAGE_KEY = "conformica.inspectorKey";

let key: Promise<string> | null = null;

async function claimKey(): Promise<string> {
  try {
    const claimed = await tauriInvoke<string>("claim_inspector_key");
    sessionStorage.setItem(STORAGE_KEY, claimed);
    return claimed;
  } catch (err) {
    const kept = sessionStorage.getItem(STORAGE_KEY);
    if (kept) return kept;
    throw err;
  }
}

/** Call an app command as the inspector. */
export async function invoke<T>(command: string, args?: InvokeArgs): Promise<T> {
  key ??= claimKey().catch((err) => {
    key = null; // let the next command try again
    throw err;
  });
  return tauriInvoke<T>(command, args, { headers: { [KEY_HEADER]: await key } });
}
