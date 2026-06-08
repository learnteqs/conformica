import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { formatServerStatus, type ServerHealth } from "./lib/serverStatus";
import { describeFindings, type LoadResult } from "./lib/findings";
import "./App.css";

function App() {
  const [health, setHealth] = useState<ServerHealth>("checking");
  const [port, setPort] = useState<number | null>(null);
  const [pkg, setPkg] = useState<LoadResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
    try {
      setPkg(await invoke<LoadResult>("load_package", { path }));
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
            <dl className="pkg">
              <dt>Name</dt>
              <dd>{pkg.name}</dd>
              <dt>Format</dt>
              <dd>{pkg.label ?? "not recognized"}</dd>
              <dt>SHA-256</dt>
              <dd className="pkg__hash" title={pkg.sha256}>
                {pkg.sha256 ? `${pkg.sha256.slice(0, 16)}…` : "—"}
              </dd>
            </dl>
          ) : (
            <p className="pane__placeholder">
              Drop a <code>.zip</code> onto the window, or use “Load package…”.
            </p>
          )}
        </section>
        <section className="pane pane--stage" aria-label="Content stage">
          <h2 className="pane__title">Stage</h2>
          <p className="pane__placeholder">The launched content renders here.</p>
        </section>
        <section className="pane pane--log" aria-label="Findings">
          <h2 className="pane__title">
            Findings{pkg ? ` — ${describeFindings(pkg.findings)}` : ""}
          </h2>
          {error && <p className="finding finding--error">{error}</p>}
          {pkg && pkg.findings.length === 0 && (
            <p className="pane__placeholder">No ingestion findings.</p>
          )}
          <ul className="findings">
            {pkg?.findings.map((finding, index) => (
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
