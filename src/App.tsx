import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, message, open } from "@tauri-apps/plugin-dialog";
import { invoke } from "./lib/ipc";
import { onOpenedFile } from "./lib/opened";
import { formatServerStatus, type ServerHealth } from "./lib/serverStatus";
import { listen } from "@tauri-apps/api/event";
import { type Finding, type LoadResult } from "./lib/findings";
import { DEFAULT_LEARNER, hostUrl, type LaunchTarget, type Learner } from "./lib/launch";
import { ManifestTree } from "./components/ManifestTree";
import ConformancePanel from "./components/ConformancePanel";
import type { Verdict } from "./lib/verdict";
import type { Manifest } from "./lib/manifest";
import { mergeEventsBySeq, type SessionEvent } from "./lib/session";
import { isTrustedCaptureMessage } from "./lib/bridge";
import { cmiMatches, filterEvents, sessionIds, type LogSeverity } from "./lib/search";
import {
  exportScopeRequest,
  findingSummary,
  terminationLabel,
  type ExportScope,
  type SessionHistoryEntry,
} from "./lib/history";
import { verdictLabel } from "./lib/verdict";
import {
  pendingNavRequest,
  sessionTerminated,
  type FlowItem,
  type NavValidity,
} from "./lib/nav";
import type { RecentPackage } from "./lib/recent";
import type { AboutInfo } from "./lib/about";
import AboutDialog from "./components/AboutDialog";
import type { CapturedCall } from "./lib/capture";
import type { CmiElement, ResumeState, TotalTime } from "./lib/cmi";
import logoUrl from "./assets/logo-dark.svg";
import "./App.css";

/** How long the wrapper gets to answer that it is closing the lesson, and how long the
 * lesson may then take before the user is told what to do (see `closeStage`). */
const CLOSE_TIMEOUT_MS = 5000;

/** One launch, as the stage runs it. */
interface Stage {
  target: LaunchTarget;
  /** The attempt mode (SES-05). */
  entry: "ab-initio" | "resume";
  token: string;
  /** The Rust session its calls belong to; null if starting one failed. */
  session: number | null;
  learner: Learner;
  /** The flow-only adl.nav.request_valid (FR-S20-06), seeded into the wrapper so the
   * content's request_valid reads answer truthfully. */
  nav?: NavValidity;
}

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
  // What the stage runs, null when it's empty. One value, so a launch changes the
  // stage exactly once: a unit must never load with another launch's settings.
  const [stage, setStage] = useState<Stage | null>(null);
  // The same, for code that outlives a render: the message listener and a launch in
  // progress. Set both with changeStage.
  const stageRef = useRef<Stage | null>(null);
  function changeStage(next: Stage | null) {
    stageRef.current = next;
    setStage(next);
    if (!next) onStageClosed.current("gone"); // nothing is left to wait for
  }
  // The unit to re-run for relaunch/reset after the stage is torn down
  // (terminate/force-kill clear the stage but not this).
  const [lastLaunch, setLastLaunch] = useState<LaunchTarget | null>(null);
  // The simulated learner (FR-LCH-05): `learner` is the editable identity; it is
  // frozen into the stage at launch so editing it can never mutate a running
  // session — only the next launch picks up a change.
  const [learner, setLearner] = useState<Learner>(DEFAULT_LEARNER);
  // Resizable inspector panes (FR-UI-05): the left and right column widths (px);
  // the middle stage flexes. A pointer-captured gutter drag adjusts them.
  const [leftW, setLeftW] = useState(280);
  const [rightW, setRightW] = useState(320);
  const resizeRef = useRef<{ which: "left" | "right"; startX: number; startW: number } | null>(
    null,
  );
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
  // Per-session history (FR-SES-04): every session in the open package with its
  // verdict, projected by Rust (get_session_history). `viewingSession` is the past
  // session being browsed read-only (null = the live session).
  const [history, setHistory] = useState<SessionHistoryEntry[]>([]);
  const [viewingSession, setViewingSession] = useState<number | null>(null);
  // Export scope selection (FR-REP-03 "any subset"): the current attempt (default),
  // all sessions, or a chosen set of session ids.
  const [exportScope, setExportScope] = useState<ExportScope>("current");
  const [selectedSessions, setSelectedSessions] = useState<Set<number>>(new Set());
  // Global search (FR-UI-07) + log filters (FR-UI-02). The search term is shared
  // across the log, data model, and findings; severity/kind/session scope the log.
  const [search, setSearch] = useState("");
  const [logSeverity, setLogSeverity] = useState<LogSeverity>("all");
  const [logKind, setLogKind] = useState<"all" | SessionEvent["kind"]>("all");
  const [logSession, setLogSession] = useState<number | "all">("all");
  const [expandedSeq, setExpandedSeq] = useState<number | null>(null);
  // Recent packages (FR-ING-07) for one-click reload — paths only.
  const [recent, setRecent] = useState<RecentPackage[]>([]);
  // About dialog (NFR-08) — null when closed.
  const [about, setAbout] = useState<AboutInfo | null>(null);
  // The stage iframe (the wrapper). Used to pin the postMessage source so a
  // nested SCO can't forge capture events (FR-S12-02 / Prime Directive 1).
  const stageIframeRef = useRef<HTMLIFrameElement>(null);
  // Per-launch resume seeds (suspend_data, up to the 64000-char SPM — too large
  // for the URL), keyed by a launch token the wrapper echoes in the handshake.
  // Keyed rather than a single ref so a rapid relaunch can't hand one wrapper
  // another launch's data; consumed (deleted) when the wrapper claims it.
  const resumeSeedsRef = useRef<Map<string, string>>(new Map());
  const launchTokenRef = useRef(0);
  // A stage being closed: the wait for it, and what to call when the wrapper reports
  // that the lesson is gone. `callsRecorded` is the latest batch on its way to Rust.
  const closing = useRef<Promise<boolean> | null>(null);
  const wrapperIsClosing = useRef(false);
  const onStageClosed = useRef<(end: "closed" | "stayed" | "gone") => void>(() => {});
  const callsRecorded = useRef<Promise<unknown>>(Promise.resolve());
  // Multi-SCO auto-advance (FR-S20-07): sessions already advanced-from (honor a
  // terminate once); the item ids visited in the current auto-walk (so a course that
  // navigates back to an already-visited SCO can't spin — bounds the walk to distinct
  // items, Prime Directive 2); and an epoch bumped by any user action that should
  // cancel a pending advance (force-kill / terminate / reset / view history / launch).
  // The chain + epoch reset on a user-initiated launch / load.
  const autoAdvancedFrom = useRef<Set<number>>(new Set());
  const autoAdvanceChain = useRef<Set<string>>(new Set());
  const autoAdvanceEpoch = useRef(0);
  function cancelAutoAdvance() {
    autoAdvanceEpoch.current += 1;
  }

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
        const p = await invoke<number | null>("server_port");
        if (cancelled) return;
        // The Mac App Store version has no server yet, so there is nothing to report.
        if (p === null) return setHealth("off");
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
    // The recent-packages list (FR-ING-07), for the empty-state picker.
    void invoke<RecentPackage[]>("get_recent").then(setRecent).catch(() => {});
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
      void invoke<SessionHistoryEntry[]>("get_session_history").then(setHistory).catch(() => {});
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
      // both share the content origin, so the origin check alone is forgeable
      // (the source-pin is the real defence; see src/lib/bridge.ts).
      if (
        !isTrustedCaptureMessage(
          event.source,
          event.origin,
          stageIframeRef.current?.contentWindow,
          contentOriginRef.current,
        )
      )
        return;
      const data = event.data as {
        conformicaScorm?: CapturedCall[];
        conformicaToken?: string;
        conformicaClosing?: boolean;
        conformicaClosed?: boolean;
        conformicaStayed?: boolean;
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
      // Rust files calls under its current session, so take them only from the launch
      // that session was started for.
      if (!stageRef.current || data?.conformicaToken !== stageRef.current.token) return;
      if (Array.isArray(data.conformicaScorm)) {
        callsRecorded.current = invoke("record_scorm_events", {
          calls: data.conformicaScorm,
        }).catch(() => {});
      }
      if (data.conformicaClosing) wrapperIsClosing.current = true;
      if (data.conformicaClosed) onStageClosed.current("closed");
      if (data.conformicaStayed) onStageClosed.current("stayed");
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
    supersedeLaunch();
    changeStage(null);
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
    // Drop the prior package's session history + browse/export selection.
    setHistory([]);
    setViewingSession(null);
    setExportScope("current");
    setSelectedSessions(new Set());
    // Reset the multi-SCO auto-advance state for the new package.
    autoAdvancedFrom.current = new Set();
    autoAdvanceChain.current = new Set();
    cancelAutoAdvance();
    // Reset the per-package log filters/search too — a stale session filter would
    // otherwise silently empty a new package's log, and its dropdown may not render
    // (it only shows for >1 session), leaving no visible way to clear it.
    setSearch("");
    setLogSeverity("all");
    setLogKind("all");
    setLogSession("all");
    setExpandedSeq(null);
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
      // Record in the recent list (FR-ING-07) with the verdict it loaded with.
      if (result.format != null) {
        const v = await invoke<Verdict>("get_verdict").catch(() => null);
        const updated = await invoke<RecentPackage[]>("record_recent", {
          entry: { path, name: result.name, label: result.label, verdict: v?.tier ?? null },
        }).catch(() => null);
        if (updated) setRecent(updated);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }

  // Reload a recent package (FR-ING-07). A moved/deleted file is non-fatal: show a
  // notice rather than a failed load.
  async function openRecent(entry: RecentPackage) {
    const exists = await invoke<boolean>("file_exists", { path: entry.path }).catch(() => true);
    if (!exists) {
      setError(`“${entry.name}” no longer exists — it may have been moved or deleted.`);
      return;
    }
    await loadPath(entry.path);
  }

  // Every action that changes the stage takes the next launch token. One that has to wait
  // on the way asks the function this returns whether it is still the latest.
  function supersedeLaunch(): () => boolean {
    const token = (launchTokenRef.current += 1);
    return () => launchTokenRef.current === token;
  }

  // Unload the running lesson, wait for its last calls and clear the stage. Many courses
  // save and finish only as their page closes; those calls belong to this session, so they
  // have to be in before anything ends it (Prime Directive 1). The wrapper stays until
  // then, or its LMS API would go with the page. A wrapper that doesn't answer is given up
  // on. One that does may be waiting for the user to answer the lesson's "Leave this
  // page?", so that wait has no limit, but Force-kill always ends it (Prime Directive 2).
  // Resolves to false if the user chose to stay: the lesson runs on, and whatever wanted
  // the stage must not happen.
  function closeStage(): Promise<boolean> {
    closing.current ??= (async () => {
      const running = stageRef.current;
      const frame = stageIframeRef.current;
      const origin = contentOriginRef.current;
      if (!running || !frame || !origin) {
        changeStage(null);
        return true;
      }
      setError(null); // a message about an earlier lesson isn't about this one
      // The user decided what comes next: a navigation request the lesson makes while it
      // closes must not launch another one.
      const { session } = running;
      const mayAdvance = session != null && !autoAdvancedFrom.current.has(session);
      if (mayAdvance) autoAdvancedFrom.current.add(session);
      wrapperIsClosing.current = false;
      const close = () => frame.contentWindow?.postMessage({ conformicaClose: true }, origin);
      let timer: ReturnType<typeof setTimeout> | undefined;
      // "gone": the user killed it or loaded another package meanwhile.
      const end = await new Promise<"closed" | "stayed" | "late" | "gone">((resolve) => {
        onStageClosed.current = resolve;
        timer = setTimeout(() => {
          if (!wrapperIsClosing.current) return resolve("late");
          setError(
            "The lesson hasn't closed yet. If it asks whether to leave the page, answer that first. Force-kill closes it without waiting.",
          );
        }, CLOSE_TIMEOUT_MS);
        close();
        frame.addEventListener("load", close); // a wrapper still loading missed the first one
      });
      clearTimeout(timer);
      frame.removeEventListener("load", close);
      if (end === "stayed") {
        // As if nothing had been pressed: the lesson may still finish and move on.
        if (mayAdvance) autoAdvancedFrom.current.delete(session);
        autoAdvanceChain.current = new Set([running.target.identifier]);
        setError(
          "The lesson is still open: it asked whether to leave the page, and the answer was no. Force-kill closes it without asking.",
        );
        return false;
      }
      setError(
        end === "late"
          ? "The lesson did not close in time, so its last SCORM calls may be missing."
          : null,
      );
      // From here on nothing more is taken from this lesson: Rust would file it under
      // whichever session comes next.
      changeStage(null);
      await callsRecorded.current;
      if (end !== "gone")
        await invoke("session_closed", { timedOut: end === "late" }).catch(() => {});
      return true;
    })().finally(() => {
      closing.current = null;
    });
    return closing.current;
  }

  // Launch a unit: derive the attempt mode from the canonical store (resume if
  // the prior attempt suspended, else ab-initio), start a new session, then point
  // the stage at the wrapper. suspend_data (which can be large) is handed over by
  // the resume handshake keyed by a per-launch token, not the URL — resumeSeedsRef
  // holds it for that reply.
  async function launchUnit(target: LaunchTarget | null, opts?: { auto?: boolean }) {
    const isLatest = supersedeLaunch();
    const token = String(launchTokenRef.current);
    if (!target) {
      changeStage(null);
      return;
    }
    // A user-initiated launch starts a fresh auto-walk and cancels any pending
    // advance; an auto one extends the walk's visited set (the cycle guard).
    if (opts?.auto) {
      autoAdvanceChain.current.add(target.identifier);
    } else {
      autoAdvanceChain.current = new Set([target.identifier]);
      cancelAutoAdvance();
    }
    // Before the resume state is read: a lesson may save it only as it closes.
    if (!(await closeStage())) return;
    // Only the same unit launched again resumes. suspend_data is per-SCO, and another
    // lesson must never inherit it (a corrupt cross-SCO resume would be a content-facing
    // lie, PD1). An auto-advance launches a NEXT activity, so it is always ab-initio.
    const again = lastLaunch?.identifier === target.identifier && lastLaunch.url === target.url;
    const resume =
      opts?.auto || !again
        ? null
        : await invoke<ResumeState | null>("get_resume_state").catch(() => null);
    // The flow-only request_valid for this unit (FR-S20-06), seeded into the wrapper.
    const nav = await invoke<NavValidity>("nav_validity", { currentId: target.identifier }).catch(
      () => null,
    );
    if (!isLatest()) return;
    if (resume) resumeSeedsRef.current.set(token, resume.suspend_data);
    setLastLaunch(target);
    setViewingSession(null); // a new launch returns the view to the live session
    // Pass the learner so Rust records the session-start audit marker (UI-06).
    const session = await invoke<number>("start_scorm_session", {
      learner,
      item: target.identifier,
    }).catch(() => null);
    if (!isLatest()) return;
    changeStage({
      target,
      entry: resume ? "resume" : "ab-initio",
      token,
      session,
      learner, // frozen for this session (LCH-05)
      nav: nav ?? undefined,
    });
  }

  // Lifecycle controls (LCH-04). Relaunch re-runs the last unit (resuming if it
  // suspended); reset records an attempt boundary then relaunches ab-initio;
  // terminate is a graceful close: the content gets to call Finish as it closes, and is
  // flagged if it hasn't by then (closeStage, session_closed);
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
    cancelAutoAdvance(); // a reset supersedes any in-flight auto-advance
    const isLatest = supersedeLaunch();
    // Its last calls belong to the attempt that ends here.
    if (!(await closeStage()) || !isLatest()) return;
    await invoke("reset_session").catch(() => {});
  }
  async function terminate() {
    cancelAutoAdvance();
    supersedeLaunch();
    await closeStage();
  }
  // No closeStage here: a killed lesson gets no chance to save or finish.
  async function forceKill() {
    cancelAutoAdvance();
    supersedeLaunch();
    await invoke("force_kill").catch(() => {});
    changeStage(null);
  }

  // Session history (FR-SES-04): browse a past session read-only. The live session
  // is the most recent; selecting a past one filters the log to it and disables the
  // lifecycle controls (they act on the live session). Relaunch, or selecting the
  // live session, returns to live.
  const liveSessionId = history.find((h) => h.is_current)?.session_id ?? null;
  const isViewingHistory = viewingSession != null && viewingSession !== liveSessionId;
  function returnToLive() {
    setViewingSession(null);
    setLogSession("all");
  }
  function selectSession(id: number) {
    if (id === liveSessionId) {
      returnToLive();
      return;
    }
    cancelAutoAdvance(); // browsing history drops any in-flight auto-advance
    setViewingSession(id);
    setLogSession(id); // read-only: the log shows only this past session's events
  }

  // Multi-SCO flow auto-advance (FR-S20-07): when the live SCO cleanly terminates
  // with a pending adl.nav.request (continue/previous/choice), launch the unit Rust
  // resolves in tree order — so a course walks SCO-to-SCO end to end. Each step is a
  // session in the SES-04 history. Guarded (Prime Directive 2): a terminate is
  // honored once; a step to an already-visited SCO is refused (so a cycle can't spin
  // and a long linear course is never falsely capped); and an epoch check drops the
  // launch if the user force-killed / terminated / switched to history / launched
  // during the resolve round-trip.
  useEffect(() => {
    if (isViewingHistory || !stage || !lastLaunch || events.length === 0) return;
    const live = events[events.length - 1].session_id;
    if (autoAdvancedFrom.current.has(live)) return;
    const sessionEvents = events.filter((e) => e.session_id === live);
    if (!sessionTerminated(sessionEvents)) return;
    const request = pendingNavRequest(sessionEvents);
    if (!request) return;
    autoAdvancedFrom.current.add(live); // honor this terminate exactly once
    const currentId = lastLaunch.identifier;
    const epoch = autoAdvanceEpoch.current;
    void invoke<FlowItem | null>("resolve_nav", { currentId, request })
      .then((next) => {
        if (autoAdvanceEpoch.current !== epoch) return; // superseded by a user action
        // resolve_nav already returns null for out-of-range / ambiguous / non-advancing
        // requests; also skip a self relaunch and a step back to a visited SCO (cycle).
        if (!next || next.identifier === currentId) return;
        if (autoAdvanceChain.current.has(next.identifier)) return;
        void launchUnit(next.target, { auto: true });
      })
      .catch(() => {});
    // launchUnit is a stable declaration; the effect re-runs on new events.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [events, stage, lastLaunch, isViewingHistory]);

  // Switch the export scope; default a fresh "selected" to every session so an
  // empty checkbox set never silently exports a static-only report.
  function changeExportScope(scope: ExportScope) {
    setExportScope(scope);
    if (scope === "selected" && selectedSessions.size === 0) {
      setSelectedSessions(new Set(history.map((h) => h.session_id)));
    }
  }
  function toggleExportSession(id: number) {
    setSelectedSessions((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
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

  // Export the conformance report (FR-REP-01/02/03): Rust asks where to save it, then
  // builds and writes it. `includeEventLogs` is the FR-REP-03 scope toggle.
  async function exportReport(format: "json" | "html") {
    if (!pkg) return;
    try {
      const saved = await invoke<boolean>("save_report", {
        format,
        request: exportScopeRequest(exportScope, selectedSessions, includeEventLogs),
      });
      if (!saved) return; // user cancelled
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
        request: exportScopeRequest(exportScope, selectedSessions, includeEventLogs),
      });
      await navigator.clipboard.writeText(json);
      setExportStatus("Copied JSON to clipboard");
    } catch (err) {
      setExportStatus(`Copy failed: ${String(err)}`);
    }
  }

  // Resizable panes (FR-UI-05): pointer-capture the gutter so the drag tracks even
  // off the thin handle; clamp the adjacent column width [180, 640].
  const PANE_MIN = 180;
  const PANE_MAX = 640;
  const clampPane = (w: number) => Math.max(PANE_MIN, Math.min(PANE_MAX, w));
  function startResize(which: "left" | "right", e: ReactPointerEvent<HTMLDivElement>) {
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    resizeRef.current = { which, startX: e.clientX, startW: which === "left" ? leftW : rightW };
  }
  function onResizeMove(e: ReactPointerEvent<HTMLDivElement>) {
    const d = resizeRef.current;
    if (!d) return;
    // A drag interrupted by pointercancel releases capture without a pointerup;
    // bail (and clear) if no button is held so the resize can't stick to the hover.
    if (e.buttons === 0) {
      resizeRef.current = null;
      return;
    }
    const delta = d.which === "left" ? e.clientX - d.startX : d.startX - e.clientX;
    const next = clampPane(d.startW + delta);
    if (d.which === "left") setLeftW(next);
    else setRightW(next);
  }
  function endResize() {
    resizeRef.current = null;
  }
  // Keyboard resize (FR-UI-05 a11y): Arrow keys nudge the divider; Shift = larger step.
  function onResizeKey(which: "left" | "right", e: ReactKeyboardEvent<HTMLDivElement>) {
    const step = e.shiftKey ? 40 : 12;
    const dir = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (dir === 0) return;
    e.preventDefault();
    // ArrowRight moves the divider right: grows the left pane / shrinks the right.
    if (which === "left") setLeftW((w) => clampPane(w + dir * step));
    else setRightW((w) => clampPane(w - dir * step));
  }

  // About dialog (NFR-08): fetch the tool/license info and open the modal.
  async function openAbout() {
    setAbout(await invoke<AboutInfo>("about_info").catch(() => null));
  }
  // Stable identity so the dialog's Escape listener doesn't re-subscribe on every
  // App render while the modal is open.
  const closeAbout = useCallback(() => setAbout(null), []);

  // Copy any panel's current (filtered) view as JSON (FR-UI-07).
  async function copyAsJson(label: string, data: unknown) {
    try {
      await navigator.clipboard.writeText(JSON.stringify(data, null, 2));
      setExportStatus(`Copied ${label} to clipboard`);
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

  // Opt-in OS file-association for .zip (FR-APP-01) — the user triggers it from the
  // Tools menu; only then is the association written. Native dialog shows the result
  // (on macOS, an explanation of why it can't register at runtime).
  async function registerOpenWith() {
    try {
      const msg = await invoke<string>("register_open_with");
      await message(msg, { title: "Register “Open With”" });
    } catch (e) {
      await message(String(e), { title: "Register “Open With”", kind: "warning" });
    }
  }

  // Native-menu actions (FR-APP-01): the Rust menu emits "menu" with the action;
  // dispatch to the same handlers as the toolbar. The ref keeps the latest closures
  // (so export sees the current package) while the listener subscribes only once.
  const onMenuRef = useRef<(action: string) => void>(() => {});
  onMenuRef.current = (action: string) => {
    if (action === "open") void pickPackage();
    else if (action === "export-html") void exportReport("html");
    else if (action === "export-json") void exportReport("json");
    else if (action === "about") void openAbout();
    else if (action === "register-zip") void registerOpenWith();
  };
  useEffect(() => {
    const unlisten = listen<string>("menu", (e) => onMenuRef.current(e.payload));
    return () => void unlisten.then((u) => u());
  }, []);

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

  // A package the system opens Conformica with (FR-APP-01) loads like a dropped one.
  // The ref keeps the latest closure, as for the menu.
  const onOpenedRef = useRef<(path: string) => void>(() => {});
  onOpenedRef.current = (path: string) => void loadPath(path);
  useEffect(() => onOpenedFile((path) => onOpenedRef.current(path)), []);

  const allFindings = [
    ...(pkg ? [...pkg.findings, ...manifestFindings] : []),
    ...sessionFindings,
  ];
  // Cap rendered rows so a 10k-event log stays responsive (FR-UI-02); the store
  // keeps every event — filters/search narrow, and a banner is shown when capped.
  const LOG_CAP = 1000;
  const sessions = useMemo(() => sessionIds(events), [events]);
  const filteredEvents = useMemo(
    () =>
      filterEvents(events, {
        search,
        severity: logSeverity,
        kind: logKind,
        session: logSession,
      }),
    [events, search, logSeverity, logKind, logSession],
  );
  const shownEvents =
    filteredEvents.length > LOG_CAP ? filteredEvents.slice(-LOG_CAP) : filteredEvents;
  const filteredCmi = search ? cmiModel.filter((el) => cmiMatches(el, search)) : cmiModel;
  const scormVersion: "12" | "2004" = pkg?.label?.startsWith("SCORM 2004") ? "2004" : "12";
  const stageSrc =
    contentOrigin && stage
      ? hostUrl(
          contentOrigin,
          stage.target,
          scormVersion,
          stage.learner,
          stage.entry,
          stage.token,
          stage.nav,
        )
      : null;

  return (
    <div className="app">
      <header className="app__header">
        <img className="app__brand" src={logoUrl} alt="Conformica" />
        <button className="app__load" onClick={pickPackage} disabled={loading}>
          {loading ? "Loading…" : "Load package…"}
        </button>
        {pkg && (
          <input
            className="app__search"
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Search log, data model, findings…"
            aria-label="Global search"
          />
        )}
        <span className={`app__health app__health--${health}`}>
          {health !== "off" && formatServerStatus(health, port)}
        </span>
        <button className="app__about" onClick={() => void openAbout()} aria-label="About Conformica">
          About
        </button>
      </header>
      <AboutDialog info={about} onClose={closeAbout} />
      <main
        className="inspector"
        style={{ gridTemplateColumns: `${leftW}px 6px minmax(0, 1fr) 6px ${rightW}px` }}
      >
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
            <>
              <p className="pane__placeholder">
                Drop a <code>.zip</code> onto the window, or use “Load package…”.
              </p>
              {recent.length > 0 && (
                <div className="recent">
                  <h3 className="recent__title">Recent</h3>
                  <ul className="recent__list">
                    {recent.map((r) => (
                      <li key={r.path}>
                        <button
                          className="recent__item"
                          onClick={() => void openRecent(r)}
                          title={r.path}
                        >
                          <span className="recent__name">{r.name}</span>
                          <span className="recent__meta">
                            {r.label ?? "unrecognized"}
                            {r.verdict ? ` · ${r.verdict}` : ""}
                          </span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </>
          )}
        </section>
        <div
          className="gutter"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize package pane"
          aria-valuemin={PANE_MIN}
          aria-valuemax={PANE_MAX}
          aria-valuenow={Math.round(leftW)}
          tabIndex={0}
          onPointerDown={(e) => startResize("left", e)}
          onPointerMove={onResizeMove}
          onPointerUp={endResize}
          onPointerCancel={endResize}
          onLostPointerCapture={endResize}
          onKeyDown={(e) => onResizeKey("left", e)}
        />
        <section className="pane pane--stage" aria-label="Content stage">
          <h2 className="pane__title">Stage</h2>
          {/* Session history switcher (FR-SES-04 / UI-06): every session with its
              verdict; click a past one to browse its log read-only. Part of the one
              session-control surface, alongside the controls and learner editor. */}
          {history.length > 0 && (
            <div className="sessions" role="group" aria-label="Session history">
              <span className="sessions__label">Sessions</span>
              <div className="sessions__list">
                {history.map((h) => {
                  const active = (viewingSession ?? liveSessionId) === h.session_id;
                  return (
                    <button
                      key={h.session_id}
                      className={`session-chip session-chip--${h.tier}${
                        active ? " session-chip--active" : ""
                      }`}
                      onClick={() => selectSession(h.session_id)}
                      aria-pressed={active}
                      title={`Session ${h.session_id} — ${verdictLabel(h.tier)} · ${findingSummary(
                        h,
                      )} · ${h.summary.call_count} calls · ${terminationLabel(h)}`}
                    >
                      <span className="session-chip__id">{h.session_id}</span>
                      {h.is_current && (
                        <span className="session-chip__live" aria-label="current session">
                          ●
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          )}
          {isViewingHistory && (
            <div className="history-banner" role="status">
              <span>
                Viewing session {viewingSession} — read-only
              </span>
              <button className="history-banner__back" onClick={returnToLive}>
                Return to current session
              </button>
            </div>
          )}
          {lastLaunch && (
            <div className="controls" role="group" aria-label="Session controls">
              <button
                className="controls__btn"
                onClick={relaunch}
                disabled={loading || isViewingHistory}
              >
                Relaunch
              </button>
              <button
                className="controls__btn"
                onClick={() => void resetAttempt()}
                disabled={loading || isViewingHistory}
              >
                Reset
              </button>
              <button
                className="controls__btn"
                onClick={() => void terminate()}
                disabled={!stage || isViewingHistory}
              >
                Terminate
              </button>
              <button
                className="controls__btn controls__btn--danger"
                onClick={() => void forceKill()}
                disabled={!stage || isViewingHistory}
              >
                Force-kill
              </button>
            </div>
          )}
          {pkg?.label?.startsWith("SCORM") && (
            <div className="learner" role="group" aria-label="Learner identity">
              <span className="learner__label">Learner</span>
              <input
                className="learner__input"
                value={learner.id}
                onChange={(e) => setLearner((l) => ({ ...l, id: e.target.value }))}
                disabled={!!stage || isViewingHistory}
                aria-label="Learner id"
                placeholder="id"
              />
              <input
                className="learner__input"
                value={learner.name}
                onChange={(e) => setLearner((l) => ({ ...l, name: e.target.value }))}
                disabled={!!stage || isViewingHistory}
                aria-label="Learner name"
                placeholder="name"
              />
              <span className="learner__note">
                {isViewingHistory
                  ? "viewing history"
                  : stage
                    ? "locked during a session"
                    : "applies to the next launch"}
              </span>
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
          <div className="pane__titlerow">
            <h2 className="pane__title">
              API calls
              {events.length
                ? ` — ${filteredEvents.length}${
                    filteredEvents.length !== events.length ? `/${events.length}` : ""
                  }`
                : ""}
            </h2>
            {events.length > 0 && (
              <button
                className="copy-btn"
                onClick={() => void copyAsJson("log", filteredEvents)}
                title="Copy the filtered log as JSON"
              >
                Copy
              </button>
            )}
          </div>
          {events.length > 0 && (
            <div className="logfilter" role="group" aria-label="Log filters">
              <select
                value={logSeverity}
                onChange={(e) => setLogSeverity(e.target.value as LogSeverity)}
                aria-label="Filter by severity"
              >
                <option value="all">all</option>
                <option value="ok">ok</option>
                <option value="error">errors</option>
              </select>
              <select
                value={logKind}
                onChange={(e) => setLogKind(e.target.value as "all" | SessionEvent["kind"])}
                aria-label="Filter by kind"
              >
                <option value="all">all kinds</option>
                <option value="scorm-call">calls</option>
                <option value="session-start">launches</option>
                <option value="reset">resets</option>
                <option value="force-kill">kills</option>
                <option value="closed">closings</option>
                <option value="capture-truncated">truncations</option>
              </select>
              {sessions.length > 1 && (
                <select
                  value={String(logSession)}
                  onChange={(e) =>
                    setLogSession(e.target.value === "all" ? "all" : Number(e.target.value))
                  }
                  // While browsing history the session switcher owns the selection;
                  // disable this filter so the two can't desync (it shows the viewed
                  // session, pinned, until "Return to current session").
                  disabled={isViewingHistory}
                  aria-label="Filter by session"
                >
                  <option value="all">all sessions</option>
                  {sessions.map((id) => (
                    <option key={id} value={id}>
                      session {id}
                    </option>
                  ))}
                </select>
              )}
            </div>
          )}
          {filteredEvents.length > LOG_CAP && (
            <p className="logcap">
              Showing the latest {LOG_CAP} of {filteredEvents.length} — refine filters to narrow.
            </p>
          )}
          {events.length > 0 && filteredEvents.length === 0 && (
            <p className="pane__placeholder">No calls match the current filters.</p>
          )}
          <ul className="calls">
            {shownEvents.map((event) => {
              // Lifecycle markers (session-start / reset / force-kill / truncation)
              // are events too — render them as a distinct boundary row, not a call.
              if (event.kind !== "scorm-call") {
                // A session-start marker carries the learner identity it launched
                // under (UI-06 audit): [id, name].
                const launchLearner =
                  event.kind === "session-start" && (event.args[0] || event.args[1])
                    ? `${event.args[1] || "—"} (${event.args[0] || "—"})`
                    : null;
                return (
                  <li
                    key={event.seq}
                    id={`call-${event.seq}`}
                    className={`call call--marker call--${event.kind}`}
                  >
                    <span className="call__fn">{event.function}</span>
                    {launchLearner && <span className="call__args">learner: {launchLearner}</span>}
                  </li>
                );
              }
              const isError = event.error_code != null && event.error_code !== "0";
              const expanded = expandedSeq === event.seq;
              return (
                <li
                  key={event.seq}
                  id={`call-${event.seq}`}
                  className={`call${isError ? " call--error" : ""}${
                    highlightedSeq === event.seq ? " call--jumped" : ""
                  }`}
                >
                  <button
                    className="call__row"
                    onClick={() => setExpandedSeq(expanded ? null : event.seq)}
                    aria-expanded={expanded}
                  >
                    <span className="call__fn">{event.function}</span>
                    {event.args.length > 0 && (
                      <span className="call__args">{event.args.join(", ")}</span>
                    )}
                    {event.return_value != null && (
                      <span className="call__ret">→ {event.return_value}</span>
                    )}
                    {isError && <span className="call__err">err {event.error_code}</span>}
                  </button>
                  {expanded && (
                    <div className="call__detail">
                      <pre>{JSON.stringify(event, null, 2)}</pre>
                      <button
                        className="copy-btn"
                        onClick={() => void copyAsJson(`call #${event.seq}`, event)}
                      >
                        Copy
                      </button>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
        <div
          className="gutter"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize conformance pane"
          aria-valuemin={PANE_MIN}
          aria-valuemax={PANE_MAX}
          aria-valuenow={Math.round(rightW)}
          tabIndex={0}
          onPointerDown={(e) => startResize("right", e)}
          onPointerMove={onResizeMove}
          onPointerUp={endResize}
          onPointerCancel={endResize}
          onLostPointerCapture={endResize}
          onKeyDown={(e) => onResizeKey("right", e)}
        />
        <section className="pane pane--log" aria-label="Conformance">
          <h2 className="pane__title">Conformance</h2>
          {error && <p className="finding finding--error">{error}</p>}
          <ConformancePanel
            verdict={verdict}
            findings={allFindings}
            hasPackage={!!pkg}
            search={search}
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
              {/* Export scope (FR-REP-03 "any subset"): current attempt, all
                  sessions, or a chosen set. Only offered once there's a choice. */}
              {history.length > 1 && (
                <label className="export__opt" title="Which sessions to include (FR-REP-03)">
                  scope
                  <select
                    value={exportScope}
                    onChange={(e) =>
                      changeExportScope(e.target.value as "current" | "all" | "selected")
                    }
                    aria-label="Export scope"
                  >
                    <option value="current">current</option>
                    <option value="all">all sessions</option>
                    <option value="selected">selected…</option>
                  </select>
                </label>
              )}
              {exportScope === "selected" && history.length > 1 && (
                <div className="export__sessions" role="group" aria-label="Sessions to export">
                  {history.map((h) => (
                    <label key={h.session_id} className="export__session">
                      <input
                        type="checkbox"
                        checked={selectedSessions.has(h.session_id)}
                        onChange={() => toggleExportSession(h.session_id)}
                      />
                      {h.session_id}
                    </label>
                  ))}
                </div>
              )}
              {exportStatus && <span className="export__status">{exportStatus}</span>}
            </div>
          )}
          <div className="pane__titlerow">
            <h2 className="pane__title">
              Data model
              {cmiModel.length
                ? ` — ${filteredCmi.length}${
                    filteredCmi.length !== cmiModel.length ? `/${cmiModel.length}` : ""
                  }`
                : ""}
            </h2>
            {cmiModel.length > 0 && (
              <button
                className="copy-btn"
                onClick={() => void copyAsJson(search ? "filtered data model" : "data model", filteredCmi)}
                title={`Copy the ${search ? "filtered " : ""}data model as JSON`}
              >
                Copy
              </button>
            )}
          </div>
          {search && cmiModel.length > 0 && filteredCmi.length === 0 && (
            <p className="pane__placeholder">No data-model elements match “{search}”.</p>
          )}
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
            {filteredCmi.map((el) => (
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
