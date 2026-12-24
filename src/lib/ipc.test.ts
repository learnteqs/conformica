import { beforeEach, describe, expect, it, vi } from "vitest";

const tauriInvoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauriInvoke }));

/** A freshly loaded inspector page: a new module instance over the same storage. */
async function loadPage() {
  vi.resetModules();
  return import("./ipc");
}

const claims = () => tauriInvoke.mock.calls.filter(([cmd]) => cmd === "claim_inspector_key").length;

describe("invoke (FR-LCH-02a inspector key)", () => {
  beforeEach(() => {
    sessionStorage.clear();
    tauriInvoke.mockReset();
    tauriInvoke.mockImplementation(async (cmd: string) =>
      cmd === "claim_inspector_key" ? "the-key" : `did ${cmd}`,
    );
  });

  it("claims the key once and sends it with every command", async () => {
    const { invoke, KEY_HEADER } = await loadPage();
    const headers = { headers: { [KEY_HEADER]: "the-key" } };
    const results = await Promise.all([invoke("a", { x: 1 }), invoke("b")]);
    expect(results).toEqual(["did a", "did b"]);
    expect(claims()).toBe(1);
    expect(tauriInvoke).toHaveBeenCalledWith("a", { x: 1 }, headers);
    expect(tauriInvoke).toHaveBeenCalledWith("b", undefined, headers);
  });

  it("keeps the order in which commands were called", async () => {
    const { invoke } = await loadPage();
    await Promise.all(["one", "two", "three"].map((cmd) => invoke(cmd)));
    expect(tauriInvoke.mock.calls.map(([cmd]) => cmd)).toEqual([
      "claim_inspector_key",
      "one",
      "two",
      "three",
    ]);
  });

  it("carries on with the kept key after a reload, when Rust no longer hands it out", async () => {
    await (await loadPage()).invoke("before");
    tauriInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "claim_inspector_key") throw "no longer handed out";
      return "ok";
    });
    const { invoke, KEY_HEADER } = await loadPage();
    await expect(invoke("after")).resolves.toBe("ok");
    expect(tauriInvoke).toHaveBeenLastCalledWith("after", undefined, {
      headers: { [KEY_HEADER]: "the-key" },
    });
  });

  it("claims again after a failed claim", async () => {
    tauriInvoke.mockRejectedValueOnce("not ready");
    const { invoke } = await loadPage();
    await expect(invoke("first")).rejects.toBe("not ready");
    await expect(invoke("second")).resolves.toBe("did second");
  });

  it("sends no command at all when there is no key", async () => {
    tauriInvoke.mockRejectedValue("no longer handed out");
    const { invoke } = await loadPage();
    await expect(invoke("anything")).rejects.toBe("no longer handed out");
    expect(tauriInvoke.mock.calls.map(([cmd]) => cmd)).toEqual(["claim_inspector_key"]);
  });
});
