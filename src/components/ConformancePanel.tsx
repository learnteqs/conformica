import type { Finding, Severity } from "../lib/findings";
import { type Verdict, verdictLabel } from "../lib/verdict";
import { findingMatches } from "../lib/search";

// FR-UI-04 conformance panel: a live verdict header over every finding (static +
// runtime), the findings grouped by severity and area with a jump-link to the
// triggering call/location, and the coverage statement that qualifies the verdict
// (FR-CNF-03). The zero-findings state is explicit — "no violations observed, see
// coverage" — never a blank pane (FR-UI-04 acceptance).

interface Props {
  verdict: Verdict | null;
  findings: Finding[];
  hasPackage: boolean;
  /** Global search term (FR-UI-07): filters the displayed rows, not the verdict. */
  search?: string;
  /** Scroll to + flash the API call with this seq (the triggering event). */
  onJumpToEvent: (seq: number) => void;
}

const SEVERITIES: Severity[] = ["error", "warning", "info"];
const SEVERITY_LABEL: Record<Severity, string> = {
  error: "Errors",
  warning: "Warnings",
  info: "Info",
};

/** The rule's area, from its id prefix — the shipped descriptive convention. */
function areaOf(ruleId: string): string {
  if (ruleId.startsWith("ING-")) return "ingestion";
  if (ruleId.startsWith("VAL-")) return "manifest";
  if (ruleId.startsWith("RT-")) return "runtime";
  return "other";
}

function FindingRow({
  finding,
  onJumpToEvent,
}: {
  finding: Finding;
  onJumpToEvent: (seq: number) => void;
}) {
  const area = areaOf(finding.rule_id);
  return (
    <li className={`finding finding--${finding.severity}`}>
      <div className="finding__head">
        <span className={`finding__area finding__area--${area}`}>{area}</span>
        <span className="finding__rule">{finding.rule_id}</span>
        {finding.event_seq != null ? (
          <button
            type="button"
            className="finding__jump"
            onClick={() => onJumpToEvent(finding.event_seq as number)}
            title="Jump to the triggering API call"
          >
            → call #{finding.event_seq}
          </button>
        ) : finding.location ? (
          <span className="finding__loc">
            {finding.location.file}
            {finding.location.line != null ? `:${finding.location.line}` : ""}
          </span>
        ) : finding.node ? (
          <span className="finding__loc">{finding.node}</span>
        ) : null}
      </div>
      <span className="finding__msg">{finding.message}</span>
      {finding.citation && <span className="finding__cite">{finding.citation}</span>}
    </li>
  );
}

function ConformancePanel({ verdict, findings, hasPackage, search, onJumpToEvent }: Props) {
  if (!hasPackage) {
    return <p className="pane__placeholder">Load a package to see its conformance verdict.</p>;
  }

  // Rust owns the verdict; until it has loaded, don't headline a tier we don't
  // have (it would falsely read "conformant" with findings already listed).
  const tier = verdict?.tier;
  // The verdict + counts are always over ALL findings; the global search only
  // filters which rows are DISPLAYED (FR-UI-07), never the conformance conclusion.
  const shown = search ? findings.filter((f) => findingMatches(f, search)) : findings;

  return (
    <div className="conformance">
      <div className={`verdict ${tier ? `verdict--${tier}` : "verdict--pending"}`} role="status">
        <span className="verdict__tier">{tier ? verdictLabel(tier) : "Verdict…"}</span>
        <span className="verdict__counts">
          {findings.length
            ? SEVERITIES.filter((s) => findings.some((f) => f.severity === s))
                .map(
                  (s) =>
                    `${findings.filter((f) => f.severity === s).length} ${SEVERITY_LABEL[s].toLowerCase()}`,
                )
                .join(", ")
            : "no findings"}
        </span>
      </div>

      {findings.length === 0 && tier === "not-tested" ? (
        <p className="pane__placeholder">No SCORM lesson has run yet, so only the package itself was checked.</p>
      ) : findings.length === 0 ? (
        <p className="conformance__clean">No violations observed — see coverage below.</p>
      ) : shown.length === 0 ? (
        <p className="pane__placeholder">No findings match “{search}”.</p>
      ) : (
        SEVERITIES.map((severity) => {
          const group = shown
            .filter((f) => f.severity === severity)
            .sort((a, b) => areaOf(a.rule_id).localeCompare(areaOf(b.rule_id)));
          if (group.length === 0) return null;
          return (
            <section key={severity} className="conformance__group" aria-label={SEVERITY_LABEL[severity]}>
              <h3 className={`conformance__grouptitle conformance__grouptitle--${severity}`}>
                {SEVERITY_LABEL[severity]} — {group.length}
              </h3>
              <ul className="findings">
                {group.map((finding, i) => (
                  <FindingRow key={`${finding.rule_id}-${i}`} finding={finding} onJumpToEvent={onJumpToEvent} />
                ))}
              </ul>
            </section>
          );
        })
      )}

      {verdict && (
        <section className="coverage" aria-label="Coverage">
          <h3 className="coverage__title">Coverage</h3>
          <dl className="coverage__list">
            <dt>Areas run</dt>
            <dd>{verdict.coverage.areas_run.join(", ") || "—"}</dd>
            <dt>Data model exercised</dt>
            <dd>{verdict.coverage.groups_exercised.join(", ") || "none"}</dd>
            <dt>Not exercised</dt>
            <dd>{verdict.coverage.groups_untested.join(", ") || "—"}</dd>
            <dt>Sessions</dt>
            <dd>{verdict.coverage.session_count}</dd>
          </dl>
          {verdict.coverage.notices.length > 0 && (
            <ul className="coverage__notices">
              {verdict.coverage.notices.map((notice, i) => (
                <li key={i}>{notice}</li>
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  );
}

export default ConformancePanel;
