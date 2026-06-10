import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import { formatServerStatus, type ServerHealth } from "./lib/serverStatus";
import { listen } from "@tauri-apps/api/event";
import { type Finding, type LoadResult } from "./lib/findings";
import { DEFAULT_LEARNER, hostUrl, type LaunchTarget } from "./lib/launch";
import { ManifestTree } from "./components/ManifestTree";
import ConformancePanel from "./components/ConformancePanel";
import type { Verdict } from "./lib/verdict";
import type { Manifest } from "./lib/manifest";
import { mergeEventsBySeq, type SessionEvent } from "./lib/session";
import type { CapturedCall } from "./lib/capture";
import type { CmiElement, ResumeState, TotalTime } from "./lib/cmi";
import "./App.css";

interface ManifestResult {
  manifest: Manifest | null;
  findings: Finding[];
  default_launch: LaunchTarget | null;
}

function App() {
  const [health, setHealth] = useState<ServerHealth>("checking");
  const [port, setPort] = useState<number | null>(null);
  const [pkg, setPkg] = useState<LoadResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manifestFindings, setManifestFindings] = useState<Finding[]>([]);
  const [manifestSummary, setManifestSummary] = useState<string | null>(null);
  const [contentOrigin, setContentOrigin] = useState<string | null>(null);
  const [stageTarget, setStageTarget] = useState<LaunchTarget | null>(null);
  // The attempt mode seeded into the next launch (SES-05): "ab-initio" or
  // "resume". lastLaunch is the unit to re-run for relaunch/reset after the
  // stage is torn down (terminate/force-kill clear stageTarget but not this).
  const [stageEntry, setStageEntry] = useState<string>("ab-initio");
  const [stageToken, setStageToken] = useState<string>("");
  const [lastLaunch, setLastLaunch] = useState<LaunchTarget | null>(null);
  const [manifest, setManifest] = useState<Manifest | null>(null);
  const [events, setEvents] = useState<SessionEvent[]>([]);
  const [sessionFindings, setSessionFindings] = useState<Finding[]>([]);
  const [cmiModel, setCmiModel] = useState<CmiElement[]>([]);
  const [totalTime, setTotalTime] = useState<TotalTime | null>(null);
  // The live, Rust-computed conformance verdict over every finding (FR-CNF-02),
  // and the call seq the conformance panel last jump-linked to, to flash it.
  const [verdict, setVerdict] = useState<Verdict | null>(null);
  const [highlightedSeq, setHighlightedSeq] = useState<number | null>(null);
  // Timer that re-applies the jump-link flash; lets a repeated click on the same
  // finding replay the flash (clear-then-reapply on the next tick).
  const flashTimer = useRef<number | undefined>(undefined);
  // Report export scope (FR-REP-03): embed the full event logs, or summaries only.
  const [includeEventLogs, setIncludeEventLogs] = useState(false);
  const [exportStatus, setExportStatus] = useState<string | null>(null);
  // The stage iframe (the wrapper). Used to pin the postMessage source so a
  // nested SCO can't forge capture events (FR-S12-02 / Prime Directive 1).
  const stageIframeRef = useRef<HTMLIFrameElement>(null);
  // Per-launch resume seeds (suspend_data, up to the 64000-char SPM — too large
  // for the URL), keyed by a launch token the wrapper echoes in the handshake.
  // Keyed rather than a single ref so a rapid relaunch can't hand one wrapper
  // another launch's data; consumed (deleted) when the wrapper claims it.
  const resumeSeedsRef = useRef<Map<string, string>>(new Map());
  const launchTokenRef = useRef(0);

  // Keep the latest package in a ref so the once-registered drop listener can
  // decide whether to prompt without re-subscribing on every load.
  const pkgRef = useRef<LoadResult | null>(null);
  useEffect(() => {
    pkgRef.current = pkg;
  }, [pkg]);

  // Embedded-server health (Phase 1 sanity check).
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const p = await invoke<number>("server_port");
        if (cancelled) return;
        setPort(p);
        const ok = await invoke<boolean>("server_health", { port: p });
        if (!cancelled) setHealth(ok ? "ok" : "unreachable");
      } catch {
        if (!cancelled) setHealth("unreachable");
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // The origin the `content` scheme resolves to, for building stage iframe URLs
  // and validating the wrapper's postMessage origin.
  const contentOriginRef = useRef<string | null>(null);
  useEffect(() => {
    void invoke<string>("content_origin")
      .then((origin) => {
        contentOriginRef.current = origin;
        setContentOrigin(origin);
      })
      .catch(() => {});
  }, []);

  // After a webview reload, Rust still holds the open workspace — restore the
  // Package view (identity + manifest) so the inspector isn't half-empty (the
  // session log restores in the effect below). We deliberately do NOT relaunch
  // the SCO: re-running it would record a duplicate session over the one being
  // reconstructed. Stable setters / hoisted applyManifest; runs once on mount.
  useEffect(() => {
    void invoke<LoadResult | null>("current_package")
      .then((result) => {
        if (!result) return;
        setPkg(result);
        if (result.label?.startsWith("SCORM")) void applyManifest(false).catch(() => {});
      })
      .catch(() => {});
    // applyManifest reads only stable setters/refs; this restores once on mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The capture spine: reconstruct the log after a reload, stream new events
  // live, and relay the wrapper's captured calls (validated by origin) into the
  // canonical Rust store, which re-emits them on "session:events".
  useEffect(() => {
    const refreshDerived = () => {
      void invoke<Finding[]>("get_session_findings").then(setSessionFindings).catch(() => {});
      void invoke<CmiElement[]>("get_cmi_model").then(setCmiModel).catch(() => {});
      void invoke<TotalTime | null>("get_total_time").then(setTotalTime).catch(() => {});
      void invoke<Verdict>("get_verdict").then(setVerdict).catch(() => {});
    };
    // Reconstruct after a reload, then stream live — merged by seq so the
    // snapshot and the stream can't drop or double-render entries.
    void invoke<SessionEvent[]>("get_session_events")
      .then((evs) => setEvents((prev) => mergeEventsBySeq(prev, evs)))
      .catch(() => {});
    refreshDerived();
    const unlisten = listen<SessionEvent[]>("session:events", (event) => {
      setEvents((prev) => mergeEventsBySeq(prev, event.payload));
      refreshDerived();
    });
    const onMessage = (event: MessageEvent) => {
      // Accept only the wrapper frame (the stage iframe), not the nested SCO —
      // both share the content origin, so the origin check alone is forgeable.
      if (event.source !== stageIframeRef.current?.contentWindow) return;
      if (event.origin !== contentOriginRef.current) return;
      const data = event.data as {
        conformicaScorm?: CapturedCall[];
        conformicaResumeReady?: boolean;
        conformicaResumeToken?: string;
      };
      // Resume handshake (SES-05): the wrapper asks for the prior attempt's
      // suspend_data, echoing its launch token; reply with that launch's seed so
      // it seeds the CMI before the SCO loads. Keyed by token so a rapid relaunch
      // can't deliver the wrong attempt's data.
      if (data?.conformicaResumeReady) {
        const token = typeof data.conformicaResumeToken === "string" ? data.conformicaResumeToken : "";
        const suspendData = resumeSeedsRef.current.get(token) ?? "";
        resumeSeedsRef.current.delete(token);
        (event.source as Window).postMessage({ conformicaSuspendData: suspendData }, event.origin);
        return;
      }
      if (Array.isArray(data?.conformicaScorm)) {
        void invoke("record_scorm_events", { calls: data.conformicaScorm }).catch(() => {});
      }
    };
    window.addEventListener("message", onMessage);
    return () => {
      void unlisten.then((stop) => stop());
      window.removeEventListener("message", onMessage);
    };
  }, []);

  async function loadPath(path: string) {
    // Loading a new package while one is open prompts to close it (FR-ING-01).
    if (pkgRef.current) {
      const proceed = await ask(
        "Close the current package and load a new one?",
        { title: "Load package", kind: "warning" },
      );
      if (!proceed) return;
    }
    setLoading(true); // visible progress immediately (< 200 ms)
    setError(null);
    setManifestFindings([]);
    setManifestSummary(null);
    setStageTarget(null);
    setManifest(null);
    // Drop the prior package's captured calls and derived views so they don't
    // linger until the new SCO streams its first event. The canonical Rust store
    // is reset in load_package; this keeps the UI in lockstep (and avoids a
    // seq-space collision in the merge-by-seq reconciliation).
    setEvents([]);
    setSessionFindings([]);
    setCmiModel([]);
    setTotalTime(null);
    setVerdict(null);
    // Drop any pending resume seeds too — they're per-package and must not carry
    // one package's suspend_data into the next.
    resumeSeedsRef.current.clear();
    try {
      const result = await invoke<LoadResult>("load_package", { path });
      setPkg(result);
      // Refresh the verdict now so a package with static (ingest) findings and no
      // runtime session yet still headlines honestly, not the null fallback.
      void invoke<Verdict>("get_verdict").then(setVerdict).catch(() => {});
      // For SCORM packages, parse + validate the manifest (FR-VAL-*).
      if (result.label?.startsWith("SCORM")) {
        try {
          // Fresh load: auto-launch the default unit into the stage (FR-LCH-03).
          await applyManifest(true);
        } catch (manifestErr) {
          // The SCORM label means a manifest was detected, so a failure here is
          // real — surface it rather than showing a clean, uninspected manifest.
          setError(`manifest parsing failed: ${String(manifestErr)}`);
        }
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }

  // Launch a unit: derive the attempt mode from the canonical store (resume if
  // the prior attempt suspended, else ab-initio), start a new session, then point
  // the stage at the wrapper. suspend_data (which can be large) is handed over by
  // the resume handshake keyed by a per-launch token, not the URL — resumeSeedsRef
  // holds it for that reply.
  async function launchUnit(target: LaunchTarget | null) {
    if (!target) {
      setStageTarget(null);
      return;
    }
    const resume = await invoke<ResumeState | null>("get_resume_state").catch(() => null);
    const token = String((launchTokenRef.current += 1));
    if (resume) resumeSeedsRef.current.set(token, resume.suspend_data);
    setStageEntry(resume ? "resume" : "ab-initio");
    setStageToken(token);
    setLastLaunch(target);
    await invoke("start_scorm_session").catch(() => {});
    setStageTarget(target);
  }

  // Lifecycle controls (LCH-04). Relaunch re-runs the last unit (resuming if it
  // suspended); reset records an attempt boundary then relaunches ab-initio;
  // terminate is a graceful close (the content is expected to have called Finish);
  // force-kill records an abnormal-termination marker so an un-terminated session
  // is flagged immediately, then tears the stage down.
  function relaunch() {
    if (lastLaunch) void launchUnit(lastLaunch);
  }
  async function resetAttempt() {
    if (!lastLaunch) return;
    // Record the attempt boundary and clear the stage so the fresh slate is
    // visible (SES-05): the data model + findings empty (scoped to the now-empty
    // attempt) and a (reset) marker enters the log. The user clicks Relaunch to
    // start the ab-initio attempt — rather than auto-rerunning, which would let a
    // deterministic SCO immediately re-write the model and mask the reset.
    await invoke("reset_session").catch(() => {});
    setStageTarget(null);
  }
  function terminate() {
    setStageTarget(null);
  }
  async function forceKill() {
    await invoke("force_kill").catch(() => {});
    setStageTarget(null);
  }

  // The conformance panel's jump-link: scroll the triggering API call into view
  // and flash it (FR-UI-04). Clear then re-apply on the next tick so clicking the
  // same finding again replays the flash (a no-op setState wouldn't re-render).
  function jumpToEvent(seq: number) {
    const row = document.getElementById(`call-${seq}`);
    row?.scrollIntoView({ behavior: "smooth", block: "center" });
    if (flashTimer.current) window.clearTimeout(flashTimer.current);
    setHighlightedSeq(null);
    flashTimer.current = window.setTimeout(() => setHighlightedSeq(seq), 0);
  }

  // Export the conformance report (FR-REP-01/02/03): pick a path, then Rust builds
  // and writes it. `includeEventLogs` is the FR-REP-03 scope toggle.
  async function exportReport(format: "json" | "html") {
    if (!pkg) return;
    const ext = format === "html" ? "html" : "json";
    const base = pkg.name.replace(/\.zip$/i, "");
    try {
      const path = await save({
        defaultPath: `${base}.report.${ext}`,
        filters: [{ name: format.toUpperCase(), extensions: [ext] }],
      });
      if (!path) return; // user cancelled
      await invoke("save_report", {
        path,
        format,
        request: { include_event_logs: includeEventLogs },
      });
      setExportStatus(`Saved ${format.toUpperCase()} report`);
    } catch (err) {
      setExportStatus(`Export failed: ${String(err)}`);
    }
  }

  // Copy the JSON report to the clipboard (FR-UI-07) via the webview clipboard API.
  async function copyReportJson() {
    if (!pkg) return;
    try {
      const json = await invoke<string>("export_report_json", {
        request: { include_event_logs: includeEventLogs },
      });
      await navigator.clipboard.writeText(json);
      setExportStatus("Copied JSON to clipboard");
    } catch (err) {
      setExportStatus(`Copy failed: ${String(err)}`);
    }
  }

  // Fetch and apply the open package's manifest. `launch` is true on a fresh
  // load (auto-launch the default unit, FR-LCH-03); false on reload-restore,
  // where the prior session is reconstructed from the Rust store and re-running
  // the SCO would record a duplicate session over it.
  async function applyManifest(launch: boolean) {
    const mr = await invoke<ManifestResult>("get_manifest");
    setManifestFindings(mr.findings);
    setManifest(mr.manifest);
    // The manifest's static findings are now cached server-side; refresh the
    // verdict so the header folds them in even before any runtime session.
    void invoke<Verdict>("get_verdict").then(setVerdict).catch(() => {});
    if (launch) launchUnit(mr.default_launch);
    if (mr.manifest) {
      setManifestSummary(
        `${mr.manifest.organizations.length} organization(s), ${mr.manifest.resources.length} resource(s)`,
      );
    }
  }

  async function pickPackage() {
    const selected = await open({
      multiple: false,
      filters: [
        { name: "Package", extensions: ["zip"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    if (typeof selected === "string") await loadPath(selected);
  }

  // Window drag-drop of a `.zip` (FR-ING-01).
  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type !== "drop") return;
      const zip = event.payload.paths.find((p) => p.toLowerCase().endsWith(".zip"));
      if (zip) void loadPath(zip);
    });
    return () => {
      void unlisten.then((stop) => stop());
    };
    // loadPath reads refs/stable setters; register the listener once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const allFindings = [
    ...(pkg ? [...pkg.findings, ...manifestFindings] : []),
    ...sessionFindings,
  ];
  const scormVersion: "12" | "2004" = pkg?.label?.startsWith("SCORM 2004") ? "2004" : "12";
  const stageSrc =
    contentOrigin && stageTarget
      ? hostUrl(contentOrigin, stageTarget, scormVersion, DEFAULT_LEARNER, stageEntry, stageToken)
      : null;

  return (
    <div className="app">
      <header className="app__header">
        <span className="app__brand">Conformica</span>
        <button className="app__load" onClick={pickPackage} disabled={loading}>
          {loading ? "Loading…" : "Load package…"}
        </button>
        <span className={`app__health app__health--${health}`}>
          {formatServerStatus(health, port)}
        </span>
      </header>
      <main className="inspector">
        <section className="pane pane--tree" aria-label="Package">
          <h2 className="pane__title">Package</h2>
          {pkg ? (
            <>
              <dl className="pkg">
                <dt>Name</dt>
                <dd>{pkg.name}</dd>
                <dt>Format</dt>
                <dd>{pkg.label ?? "not recognized"}</dd>
                <dt>SHA-256</dt>
                <dd className="pkg__hash" title={pkg.sha256}>
                  {pkg.sha256 ? `${pkg.sha256.slice(0, 16)}…` : "—"}
                </dd>
                {manifestSummary && (
                  <>
                    <dt>Manifest</dt>
                    <dd>{manifestSummary}</dd>
                  </>
                )}
              </dl>
              {manifest && (
                // Key by package identity so the tree (and its node selection)
                // resets when a new package loads, rather than showing stale detail.
                <ManifestTree
                  key={pkg.sha256}
                  manifest={manifest}
                  findings={manifestFindings}
                  onLaunch={launchUnit}
                />
              )}
            </>
          ) : (
            <p className="pane__placeholder">
              Drop a <code>.zip</code> onto the window, or use “Load package…”.
            </p>
          )}
        </section>
        <section className="pane pane--stage" aria-label="Content stage">
          <h2 className="pane__title">Stage</h2>
          {lastLaunch && (
            <div className="controls" role="group" aria-label="Session controls">
              <button className="controls__btn" onClick={relaunch} disabled={loading}>
                Relaunch
              </button>
              <button
                className="controls__btn"
                onClick={() => void resetAttempt()}
                disabled={loading}
              >
                Reset
              </button>
              <button className="controls__btn" onClick={terminate} disabled={!stageTarget}>
                Terminate
              </button>
              <button
                className="controls__btn controls__btn--danger"
                onClick={() => void forceKill()}
                disabled={!stageTarget}
              >
                Force-kill
              </button>
            </div>
          )}
          {stageSrc ? (
            // The wrapper (cross-origin `content` scheme) hosts scorm-again and
            // nests the SCO; isolation is the origin boundary + CSP (FR-LCH-02).
            <iframe
              ref={stageIframeRef}
              className="stage__frame"
              src={stageSrc}
              title="Launched content"
            />
          ) : (
            <p className="pane__placeholder">The launched content renders here.</p>
          )}
          <h2 className="pane__title">
            API calls{events.length ? ` — ${events.length}` : ""}
          </h2>
          <ul className="calls">
            {events.map((event) => {
              // Lifecycle markers (reset / force-kill) are events too — render
              // them as a distinct boundary row, not a SCORM call.
              if (event.kind !== "scorm-call") {
                return (
                  <li key={event.seq} className={`call call--marker call--${event.kind}`}>
                    <span className="call__fn">{event.function}</span>
                  </li>
                );
              }
              const isError = event.error_code != null && event.error_code !== "0";
              return (
                <li
                  key={event.seq}
                  id={`call-${event.seq}`}
                  className={`call${isError ? " call--error" : ""}${
                    highlightedSeq === event.seq ? " call--jumped" : ""
                  }`}
                >
                  <span className="call__fn">{event.function}</span>
                  {event.args.length > 0 && (
                    <span className="call__args">{event.args.join(", ")}</span>
                  )}
                  {event.return_value != null && (
                    <span className="call__ret">→ {event.return_value}</span>
                  )}
                  {isError && <span className="call__err">err {event.error_code}</span>}
                </li>
              );
            })}
          </ul>
        </section>
        <section className="pane pane--log" aria-label="Conformance">
          <h2 className="pane__title">Conformance</h2>
          {error && <p className="finding finding--error">{error}</p>}
          <ConformancePanel
            verdict={verdict}
            findings={allFindings}
            hasPackage={!!pkg}
            onJumpToEvent={jumpToEvent}
          />
          {pkg && (
            <div className="export" role="group" aria-label="Export report">
              <button className="export__btn" onClick={() => void exportReport("json")}>
                Export JSON
              </button>
              <button className="export__btn" onClick={() => void exportReport("html")}>
                Export HTML
              </button>
              <button className="export__btn" onClick={() => void copyReportJson()}>
                Copy JSON
              </button>
              <label className="export__opt" title="Embed the full event logs (FR-REP-03)">
                <input
                  type="checkbox"
                  checked={includeEventLogs}
                  onChange={(e) => setIncludeEventLogs(e.target.checked)}
                />
                full logs
              </label>
              {exportStatus && <span className="export__status">{exportStatus}</span>}
            </div>
          )}
          <h2 className="pane__title">
            Data model{cmiModel.length ? ` — ${cmiModel.length}` : ""}
          </h2>
          {totalTime && (
            <div
              className="cmi__total"
              title={`LMS-accumulated across ${totalTime.sessions} session(s)`}
            >
              <span className="cmi__path">{totalTime.element}</span>
              {/* key re-mounts the value so the flash animation replays on change */}
              <span className="cmi__val" key={totalTime.sessions}>
                {totalTime.value}
              </span>
              <span className="cmi__perm cmi__perm--ro">ro</span>
              <span className="cmi__hist">{totalTime.sessions}×</span>
            </div>
          )}
          <ul className="cmi">
            {cmiModel.map((el) => (
              <li key={el.element} className="cmi__el">
                <span className="cmi__path">{el.element}</span>
                {/* key by write count: a new write re-mounts the value, replaying
                    the change-flash; unchanged rows don't re-mount (FR-UI-03). */}
                <span className="cmi__val" key={el.writes.length}>
                  {el.value || "—"}
                </span>
                <span className={`cmi__perm cmi__perm--${el.permission}`}>{el.permission}</span>
                {el.writes.length > 1 && (
                  <span className="cmi__hist" title={`${el.writes.length} writes`}>
                    {el.writes.length}×
                  </span>
                )}
              </li>
            ))}
          </ul>
        </section>
      </main>
    </div>
  );
}

export default App;
