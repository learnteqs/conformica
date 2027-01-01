import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { LaunchTarget } from "./lib/launch";
import type { Manifest } from "./lib/manifest";
import type { SessionEvent } from "./lib/session";

// The inspector against a stand-in for Rust and the webview: what the stage loads, when,
// and which session a lesson's calls end up in (FR-S20-07, FR-LCH-04).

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
const course: Manifest = {
  identifier: "course",
  default_organization: "org",
  organizations: [
    {
      identifier: "org",
      title: "Course",
      items: lessons.map((lesson) => ({
        identifier: lesson.identifier,
        title: lesson.identifier,
        identifierref: null,
        parameters: null,
        launch_url: lesson.url,
        sequencing: null,
        items: [],
      })),
    },
  ],
  resources: [],
};
const indexOf = (id: unknown) => lessons.findIndex((l) => l.identifier === id);

/** What happened, in order: a session began in Rust, the stage loaded a page, a call was
 * filed under a session. */
let log: string[];
/** The sessions that Rust was told are closed, and whether in time. */
let closings: string[];
/** The calls the running lesson makes as it closes. */
let lastCalls: { function: string; args: string[]; error_code: string }[];
/** Whether the wrapper answers when it is told to close the lesson. */
let wrapperAnswers: boolean;
/** Whether the lesson asks "Leave this page?", which `userLeaves` then answers. */
let lessonAsks: boolean;
let userLeaves: ((leave: boolean) => void) | null;
/** Whether the wrapper page has loaded and hears what it is told. */
let wrapperLoaded: boolean;
/** Runs while Rust is starting the next session. */
let duringStart: (() => void) | null;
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
      return { manifest: course, findings: [], default_launch: lessons[0] };
    case "nav_validity": {
      const at = indexOf(args.currentId);
      return { continue: at < lessons.length - 1, previous: at > 0, choice: [] };
    }
    case "resolve_nav": {
      const next = lessons[indexOf(args.currentId) + 1];
      return next ? { identifier: next.identifier, target: next } : null;
    }
    case "start_scorm_session":
      duringStart?.();
      session += 1;
      log.push(`session ${session}`);
      stream(event({ kind: "session-start", function: "(session start)" }));
      return session;
    case "record_scorm_events": {
      const calls = args.calls as typeof lastCalls;
      log.push(...calls.map((c) => `session ${session}: ${[c.function, ...c.args].join(" ")}`));
      stream(...calls.map((c) => event(c)));
      return null;
    }
    case "session_closed":
      closings.push(`session ${session}${args.timedOut ? " late" : ""} after ${log.length}`);
      return null;
    case "reset_session":
      log.push("reset");
      return null;
    case "get_resume_state":
      return log.some((line) => line.includes("cmi.suspend_data")) ? { suspend_data: "page 3" } : null;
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
        const resumed = q.get("entry") === "resume" ? " resumed" : "";
        log.push(`load ${q.get("sco")} continue=${q.get("navContinue")} previous=${q.get("navPrevious")}${resumed}`);
      }
    }
  }
}

/** The wrapper page (host.html): told to close the lesson, it sends that lesson's last
 * calls and then says that the lesson is gone, or that it stayed. */
const wrapper = {
  postMessage(message: { conformicaClose?: boolean }) {
    if (!message.conformicaClose || !wrapperLoaded) return;
    const conformicaToken = new URL(document.querySelector("iframe")!.src).searchParams.get("token");
    const close = () => {
      if (lastCalls.length) fromWrapper({ conformicaScorm: lastCalls, conformicaToken });
      fromWrapper({ conformicaClosed: true, conformicaToken });
    };
    if (!wrapperAnswers) return;
    fromWrapper({ conformicaClosing: true, conformicaToken });
    if (!lessonAsks) setTimeout(close, 5);
    else
      userLeaves = (leave) => {
        userLeaves = null;
        if (leave) close();
        else fromWrapper({ conformicaStayed: true, conformicaToken });
      };
  },
};

function fromWrapper(data: unknown) {
  const message = new Event("message");
  window.dispatchEvent(Object.assign(message, { data, source: wrapper, origin: "content://localhost" }));
}

function press(label: string) {
  [...document.querySelectorAll("button")].find((b) => b.textContent === label)!.click();
}

const save = { function: "LMSSetValue", args: ["cmi.suspend_data", "page 3"], error_code: "0" };
const commit = { function: "LMSCommit", args: [""], error_code: "0" };
const finish = { function: "LMSFinish", args: [""], error_code: "0" };
const loadLesson1 = "load /sco1.html continue=true previous=false";
const savedAndFinished = [
  "session 1: LMSSetValue cmi.suspend_data page 3",
  "session 1: LMSCommit ",
  "session 1: LMSFinish ",
];

beforeEach(async () => {
  log = [];
  lastCalls = [];
  closings = [];
  wrapperAnswers = true;
  wrapperLoaded = true;
  lessonAsks = false;
  userLeaves = null;
  duringStart = null;
  vi.spyOn(HTMLIFrameElement.prototype, "contentWindow", "get").mockReturnValue(
    wrapper as unknown as Window,
  );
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
  vi.restoreAllMocks();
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
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Relaunch");
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1, "session 2", loadLesson1]));
});

it("files what a lesson does as it closes under its own session, and resumes from it", async () => {
  lastCalls = [save, commit, finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Relaunch");
  await vi.waitFor(() =>
    expect(log).toEqual([
      "session 1",
      loadLesson1,
      ...savedAndFinished,
      "session 2",
      `${loadLesson1} resumed`,
    ]),
  );
});

it("never hands a closed lesson's saved data to another lesson", async () => {
  lastCalls = [save, commit, finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  document.querySelectorAll<HTMLButtonElement>(".tree__launch")[1].click();
  await vi.waitFor(() =>
    expect(log).toEqual([
      "session 1",
      loadLesson1,
      ...savedAndFinished,
      "session 2",
      "load /sco2.html continue=true previous=true",
    ]),
  );
});

it("keeps a lesson's last calls when the user terminates it or resets the attempt", async () => {
  lastCalls = [save, commit, finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Terminate");
  await vi.waitFor(() => expect(document.querySelector("iframe")).toBeNull());
  expect(log).toEqual(["session 1", loadLesson1, ...savedAndFinished]);
  await vi.waitFor(() => expect(closings).toEqual(["session 1 after 5"])); // after its last call

  lastCalls = [finish];
  log = [];
  press("Relaunch");
  await vi.waitFor(() => expect(log).toEqual(["session 2", loadLesson1]));
  press("Reset");
  await vi.waitFor(() => expect(document.querySelector("iframe")).toBeNull());
  await vi.waitFor(() =>
    expect(log).toEqual(["session 2", loadLesson1, "session 2: LMSFinish ", "reset"]),
  );
  expect(closings).toEqual(["session 1 after 5", "session 2 after 3"]); // before the reset
});

it("doesn't follow a navigation request that a lesson makes as the user closes it", async () => {
  lastCalls = [{ function: "SetValue", args: ["adl.nav.request", "continue"], error_code: "0" }, finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Relaunch");
  await vi.waitFor(() => expect(log.slice(4)).toEqual(["session 2", loadLesson1]));
  await new Promise((resolve) => setTimeout(resolve, 100));
  expect(log).toHaveLength(6);
});

it("moves on from a lesson that won't close, and never counts its calls for the next one", async () => {
  wrapperAnswers = false;
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  const conformicaToken = new URL(document.querySelector("iframe")!.src).searchParams.get("token");
  const lateFinish = () => fromWrapper({ conformicaScorm: [finish], conformicaToken });
  duringStart = lateFinish;
  press("Relaunch");
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1, "session 2", loadLesson1]), 8000);
  expect(document.body.textContent).toContain("did not close in time");
  expect(closings).toEqual(["session 1 late after 2"]);
  lateFinish();
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(log).toHaveLength(4);
}, 10_000);

it("closes a lesson whose wrapper is still loading once it has loaded", async () => {
  wrapperLoaded = false;
  lastCalls = [finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Relaunch");
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(log).toHaveLength(2);
  wrapperLoaded = true;
  document.querySelector("iframe")!.dispatchEvent(new Event("load"));
  await vi.waitFor(() =>
    expect(log).toEqual(["session 1", loadLesson1, "session 1: LMSFinish ", "session 2", loadLesson1]),
  );
});

it("does nothing more when the user answers the lesson's question by staying", async () => {
  lessonAsks = true;
  lastCalls = [finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  for (const label of ["Terminate", "Reset", "Relaunch", "Terminate"]) {
    press(label);
    await vi.waitFor(() => expect(userLeaves).not.toBeNull());
    userLeaves!(false);
    await vi.waitFor(() => expect(document.body.textContent).toContain("still open"));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(log).toEqual(["session 1", loadLesson1]);
    expect(document.querySelector("iframe")).not.toBeNull();
    expect(closings).toEqual([]);
  }
  press("Terminate");
  await vi.waitFor(() => expect(userLeaves).not.toBeNull());
  userLeaves!(true);
  await vi.waitFor(() => expect(closings).toEqual(["session 1 after 3"]));
  expect(document.querySelector("iframe")).toBeNull();
  expect(document.body.textContent).not.toContain("still open");
});

it("still walks on from a lesson that the user stayed on", async () => {
  lessonAsks = true;
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  document.querySelectorAll<HTMLButtonElement>('button[title="Launch"]')[1].click();
  await vi.waitFor(() => expect(userLeaves).not.toBeNull());
  userLeaves!(false);
  await vi.waitFor(() => expect(document.body.textContent).toContain("still open"));
  lessonAsks = false;
  lessonAsksToContinueAndEnds();
  await vi.waitFor(() =>
    expect(log).toEqual(["session 1", loadLesson1, "session 2", "load /sco2.html continue=true previous=true"]),
  );
});

it("waits for as long as the lesson's question is open", async () => {
  lessonAsks = true;
  lastCalls = [finish];
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Terminate");
  await vi.waitFor(() => expect(document.body.textContent).toContain("hasn't closed yet"), 8000);
  expect(document.querySelector("iframe")).not.toBeNull();
  expect(closings).toEqual([]);
  userLeaves!(true);
  await vi.waitFor(() => expect(closings).toEqual(["session 1 after 3"])); // in time
  expect(log).toEqual(["session 1", loadLesson1, "session 1: LMSFinish "]);
  expect(document.body.textContent).not.toContain("hasn't closed yet");
}, 10_000);

it("stops waiting for a lesson that the user kills", async () => {
  wrapperAnswers = false;
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  press("Terminate");
  press("Force-kill");
  await vi.waitFor(() => expect(document.querySelector("iframe")).toBeNull());
  press("Relaunch");
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1, "session 2", loadLesson1]));
  expect(document.body.textContent).not.toContain("did not close in time");
  expect(closings).toEqual([]); // the kill has its own marker
});

it("shows no server status in the Mac App Store version, which has no server", async () => {
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  expect(backend.invoke).toHaveBeenCalledWith("server_port");
  expect(document.body.textContent).not.toContain("embedded server");
});

it("saves the report in the format that the File menu item names", async () => {
  // FR-APP-01, FR-REP-01/02: the two File menu items save HTML and JSON, with the same
  // scope as the Conformance pane's Export HTML and Export JSON buttons.
  await vi.waitFor(() => expect(log).toEqual(["session 1", loadLesson1]));
  const menu = backend.listeners.get("menu") as Handler;
  const saves = () => backend.invoke.mock.calls.filter(([command]) => command === "save_report");
  menu({ payload: "export-html" });
  await vi.waitFor(() => expect(saves()).toHaveLength(1));
  menu({ payload: "export-json" });
  await vi.waitFor(() => expect(saves()).toHaveLength(2));
  press("Export HTML");
  press("Export JSON");
  await vi.waitFor(() => expect(saves()).toHaveLength(4));
  const [html, json, htmlButton, jsonButton] = saves().map(([, args]) => args);
  expect(html).toMatchObject({ format: "html" });
  expect(json).toMatchObject({ format: "json" });
  expect(html).toEqual(htmlButton);
  expect(json).toEqual(jsonButton);
});
