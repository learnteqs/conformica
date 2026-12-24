// The coverage-qualified conformance verdict (FR-CNF-02/03), mirroring the Rust
// `rules::Verdict`. Rust owns the verdict; this is the view's type for it.

export type VerdictTier =
  | "non-conformant"
  | "indeterminate"
  | "not-tested"
  | "conformant-with-warnings"
  | "conformant";

/** What a verdict's scope actually exercised (FR-CNF-03). */
export interface Coverage {
  areas_run: string[];
  groups_exercised: string[];
  groups_untested: string[];
  notices: string[];
  session_count: number;
}

/** A coverage-qualified verdict — the tier plus what it is based on. */
export interface Verdict {
  tier: VerdictTier;
  coverage: Coverage;
}

/** Human label for a verdict tier. */
export function verdictLabel(tier: VerdictTier): string {
  switch (tier) {
    case "non-conformant":
      return "Non-conformant";
    case "indeterminate":
      return "Indeterminate — not certified";
    case "not-tested":
      return "Not tested";
    case "conformant-with-warnings":
      return "Conformant with warnings";
    case "conformant":
      return "Conformant";
  }
}
