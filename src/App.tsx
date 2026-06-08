import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { formatServerStatus, type ServerHealth } from "./lib/serverStatus";
import { describeFindings, type Finding, type LoadResult } from "./lib/findings";
import { contentUrl } from "./lib/launch";
import { ManifestTree } from "./components/ManifestTree";
import type { Manifest } from "./lib/manifest";
import "./App.css";

interface ManifestResult {
  manifest: Manifest | null;
  findings: Finding[];
  default_launch_url: string | null;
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
  const [stageLaunchPath, setStageLaunchPath] = useState<string | null>(null);
  const [manifest, setManifest] = useState<Manifest | null>(null);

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

  // The origin the `content` scheme resolves to, for building stage iframe URLs.
  useEffect(() => {
    void invoke<string>("content_origin")
      .then(setContentOrigin)
      .catch(() => {});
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
    setStageLaunchPath(null);
    setManifest(null);
    try {
      const result = await invoke<LoadResult>("load_package", { path });
      setPkg(result);
      // For SCORM packages, parse + validate the manifest (FR-VAL-*).
      if (result.label?.startsWith("SCORM")) {
        try {
          const mr = await invoke<ManifestResult>("get_manifest");
          setManifestFindings(mr.findings);
          setManifest(mr.manifest);
          // Auto-launch the default unit into the stage (FR-LCH-03).
          setStageLaunchPath(mr.default_launch_url);
          if (mr.manifest) {
            setManifestSummary(
              `${mr.manifest.organizations.length} organization(s), ${mr.manifest.resources.length} resource(s)`,
            );
          }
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
  }, []);

  const allFindings = pkg ? [...pkg.findings, ...manifestFindings] : [];
  const stageSrc =
    contentOrigin && stageLaunchPath ? contentUrl(contentOrigin, stageLaunchPath) : null;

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
                  onLaunch={(launchPath) => setStageLaunchPath(launchPath)}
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
          {stageSrc ? (
            // Served from the cross-origin `content` scheme; isolation is by that
            // origin boundary + CSP, not the sandbox attribute (FR-LCH-02).
            <iframe className="stage__frame" src={stageSrc} title="Launched content" />
          ) : (
            <p className="pane__placeholder">The launched content renders here.</p>
          )}
        </section>
        <section className="pane pane--log" aria-label="Findings">
          <h2 className="pane__title">
            Findings{pkg ? ` — ${describeFindings(allFindings)}` : ""}
          </h2>
          {error && <p className="finding finding--error">{error}</p>}
          {pkg && allFindings.length === 0 && (
            <p className="pane__placeholder">No findings.</p>
          )}
          <ul className="findings">
            {allFindings.map((finding, index) => (
              <li key={index} className={`finding finding--${finding.severity}`}>
                <span className="finding__rule">{finding.rule_id}</span>
                <span className="finding__msg">{finding.message}</span>
                {finding.location && (
                  <span className="finding__loc">
                    {finding.location.file}
                    {finding.location.line != null ? `:${finding.location.line}` : ""}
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
