// Mirrors the Rust `recent::RecentPackage` (FR-ING-07). Paths only — reloading a
// recent package re-reads the file from disk; no content is stored here.

export interface RecentPackage {
  path: string;
  name: string;
  label?: string | null;
  /** The verdict tier when last opened (e.g. "conformant-with-warnings"). */
  verdict?: string | null;
}
