import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatServerStatus, type ServerHealth } from "./lib/serverStatus";
import "./App.css";

function App() {
  const [health, setHealth] = useState<ServerHealth>("checking");
  const [port, setPort] = useState<number | null>(null);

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

  return (
    <div className="app">
      <header className="app__header">
        <span className="app__brand">Conformica</span>
        <span className="app__tagline">
          conformance lab for e-learning content
        </span>
        <span className={`app__health app__health--${health}`}>
          {formatServerStatus(health, port)}
        </span>
      </header>
      <main className="inspector">
        <section className="pane pane--tree" aria-label="Package tree">
          <h2 className="pane__title">Package</h2>
          <p className="pane__placeholder">
            The manifest tree appears here once a package is loaded.
          </p>
        </section>
        <section className="pane pane--stage" aria-label="Content stage">
          <h2 className="pane__title">Stage</h2>
          <p className="pane__placeholder">The launched content renders here.</p>
        </section>
        <section className="pane pane--log" aria-label="Event log">
          <h2 className="pane__title">Log</h2>
          <p className="pane__placeholder">
            Live API calls and findings stream here.
          </p>
        </section>
      </main>
    </div>
  );
}

export default App;
