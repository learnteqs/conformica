import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { LaunchTarget } from "./lib/launch";
import type { SessionEvent } from "./lib/session";

// The inspector against a stand-in for Rust and the webview: what the stage loads, and
// when, during a multi-SCO walk (FR-S20-07).

type Handler = (event: { payload: unknown }) => void;
const backend = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Map<string, unknown>(),
  drop: null as unknown,
}));
vi.mock("./lib/ipc", () => ({ invoke: backend.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: unknown) => {
    backend.listeners.set(name, handler);
    return () => {};
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (handler: unknown) => {
      backend.drop = handler;
      return () => {};
    },
  }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn(), message: vi.fn(), open: vi.fn() }));

import App from "./App";

const lessons: LaunchTarget[] = [1, 2, 3].map((n) => ({ identifier: `sco-${n}`, url: `sco${n}.html` }));
const indexOf = (id: unknown) => lessons.findIndex((l) => l.identifier === id);

/** What happened, in order: a session began in Rust, or the stage loaded a page. */
let log: string[];
let session: number;
let seq: number;
let root: Root;
let observer: MutationObserver;

/** Rust's answers. Each takes a moment, as over real IPC, so the UI renders meanwhile. */
async function answer(command: string, args: Record<string, unknown> = {}): Promise<unknown> {
  await new Promise((resolve) => setTimeout(resolve, 5));
  switch (command) {
    case "content_origin":
      return "content://localhost";
    case "load_package":
      return { name: "course.zip", sha256: "00", format: null, label: "SCORM 2004 4th Edition", findings: [] };
    case "get_manifest":
      return { manifest: null, findings: [], default_launch: lessons[0] };
    case "nav_validity": {
      const at = indexOf(args.currentId);
      return { continue: at < lessons.length - 1, previous: at > 0, choice: [] };
    }
    case "resolve_nav": {
      const next = lessons[indexOf(args.currentId) + 1];
      return next ? { identifier: next.identifier, target: next } : null;
    }
    case "start_scorm_session":
      session += 1;
      log.push(`session ${session}`);
      stream(event({ kind: "session-start", function: "(session start)" }));
      return session;
    case "get_recent":
    case "get_session_events":
    case "get_session_findings":
    case "get_cmi_model":
    case "get_session_history":
      return [];
    default:
      return null;
  }
}

function event(over: Partial<SessionEvent>): SessionEvent {
  return {
    seq: seq++,
    session_id: session,
    transport: "scorm",
    kind: "scorm-call",
    timestamp_ms: 0,
    function: "",
    args: [],
    ...over,
  };
}

function stream(...events: SessionEvent[]) {
  (backend.listeners.get("session:events") as Handler)({ payload: events });
}

function lessonAsksToContinueAndEnds() {
  stream(
    event({ function: "SetValue", args: ["adl.nav.request", "continue"], error_code: "0" }),
    event({ function: "Terminate", args: [""], error_code: "0" }),
  );
}

function noteLoads(records: MutationRecord[]) {
  for (const record of records) {
    const nodes = record.type === "attributes" ? [record.target] : [...record.addedNodes];
    for (const node of nodes) {
      const frames =
        node instanceof HTMLIFrameElement
          ? [node]
          : node instanceof HTMLElement
            ? [...node.querySelectorAll("iframe")]
            : [];
      for (const frame of frames) {
        const q = new URL(frame.src).searchParams;
        log.push(`load ${q.get("sco")} continue=${q.get("navContinue")} previous=${q.get("navPrevious")}`);
      }
    }
  }
}

beforeEach(async () => {
  log = [];
  session = 0;
  seq = 0;
  backend.invoke.mockReset().mockImplementation(answer);
  const container = document.body.appendChild(document.createElement("div"));
  observer = new MutationObserver(noteLoads);
  observer.observe(container, { subtree: true, childList: true, attributes: true, attributeFilter: ["src"] });
  root = createRoot(container);
  root.render(<App />);
  await vi.waitFor(() => expect(backend.drop).not.toBeNull());
  (backend.drop as Handler)({ payload: { type: "drop", paths: ["/course.zip"] } });
});

afterEach(() => {
  observer.disconnect();
  root.unmount();
  document.body.innerHTML = "";
  backend.drop = null;
  backend.listeners.clear();
});

it("walks a course by loading each lesson once, in its own session and with its own settings", async () => {
  const lesson1 = ["session 1", "load /sco1.html continue=true previous=false"];
  const lesson2 = ["session 2", "load /sco2.html continue=true previous=true"];
  const lesson3 = ["session 3", "load /sco3.html continue=false previous=true"];
  await vi.waitFor(() => expect(log).toEqual(lesson1));
  lessonAsksToContinueAndEnds();
  await vi.waitFor(() => expect(log).toEqual([...lesson1, ...lesson2]));
  lessonAsksToContinueAndEnds();
  await vi.waitFor(() => expect(log).toEqual([...lesson1, ...lesson2, ...lesson3]));
});

it("starts the new session before a relaunched lesson loads", async () => {
  const load = "load /sco1.html continue=true previous=false";
  await vi.waitFor(() => expect(log).toEqual(["session 1", load]));
  const relaunch = [...document.querySelectorAll("button")].find((b) => b.textContent === "Relaunch");
  relaunch!.click();
  await vi.waitFor(() => expect(log).toEqual(["session 1", load, "session 2", load]));
});
