import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
const listen = vi.hoisted(() => vi.fn());
vi.mock("./ipc", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

import { onOpenedFile } from "./opened";

/** Rust's side: a path that waits, and is handed over once. */
let waiting: string | null;
let announce: () => void;
const stop = vi.fn();

const settle = () => new Promise((resolve) => setTimeout(resolve));

describe("onOpenedFile (FR-APP-01 Open With)", () => {
  beforeEach(() => {
    waiting = null;
    stop.mockReset();
    invoke.mockReset().mockImplementation(async () => {
      const path = waiting;
      waiting = null;
      return path;
    });
    listen.mockReset().mockImplementation(async (_event: string, handler: () => void) => {
      announce = handler;
      return stop;
    });
  });

  it("loads the package the app was started with", async () => {
    waiting = "/courses/first.zip";
    const load = vi.fn();
    onOpenedFile(load);
    await settle();
    expect(invoke).toHaveBeenCalledWith("take_opened_file");
    expect(load.mock.calls).toEqual([["/courses/first.zip"]]);
  });

  it("loads nothing on a plain start", async () => {
    const load = vi.fn();
    onOpenedFile(load);
    await settle();
    expect(load).not.toHaveBeenCalled();
  });

  it("loads a package that arrives while the app is running, once", async () => {
    const load = vi.fn();
    onOpenedFile(load);
    await settle();
    waiting = "/courses/second.zip";
    announce();
    announce();
    await settle();
    expect(load.mock.calls).toEqual([["/courses/second.zip"]]);
  });

  it("only asks once it is listening, so a path can't slip through", async () => {
    let listening: (stop: () => void) => void = () => {};
    listen.mockReturnValue(new Promise((resolve) => (listening = resolve)));
    onOpenedFile(vi.fn());
    await settle();
    expect(invoke).not.toHaveBeenCalled();
    listening(stop);
    await settle();
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("stops listening", async () => {
    onOpenedFile(vi.fn())();
    await settle();
    expect(stop).toHaveBeenCalledTimes(1);
  });
});
