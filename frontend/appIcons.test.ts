import { beforeEach, describe, expect, it, vi } from "vitest";

// Make service.ts treat this as the Tauri desktop runtime so getAppIcons
// actually reaches invoke(); the real module is otherwise untouched.
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  isTauri: () => true,
}));

import { invoke } from "@tauri-apps/api/core";
import { clearAppIconMemoryCache, ingestAppIcons } from "./service";
import { MAX_ICON_CACHE_ENTRIES } from "./iconCache";

const inv = vi.mocked(invoke);
const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function harness() {
  let state: Record<string, string> = {};
  const setIcons = (
    updater: (prev: Record<string, string>) => Record<string, string>,
  ) => {
    state = updater(state);
  };
  return {
    setIcons,
    get state() {
      return state;
    },
  };
}

describe("ingestAppIcons 缓存重试", () => {
  beforeEach(() => {
    inv.mockReset();
    clearAppIconMemoryCache();
  });

  it('未解析的 "" 占位下次刷新会重试，真图标不再重复请求', async () => {
    const h = harness();

    // First report: Qoder not running -> nothing resolved -> "" placeholder.
    inv.mockResolvedValueOnce({});
    ingestAppIcons(h.setIcons, ["Qoder.exe"]);
    expect(h.state["Qoder.exe"]).toBe("");
    await tick();

    // Next report refresh (focus/visibility/stats-changed): Qoder now running.
    inv.mockResolvedValueOnce({
      "Qoder.exe": "data:image/png;base64,AAA",
    });
    ingestAppIcons(h.setIcons, ["Qoder.exe"]);
    await tick();
    expect(inv).toHaveBeenCalledTimes(2);
    expect(h.state["Qoder.exe"]).toBe("data:image/png;base64,AAA");

    // A resolved data URL must never be re-requested.
    ingestAppIcons(h.setIcons, ["Qoder.exe"]);
    await tick();
    expect(inv).toHaveBeenCalledTimes(2);
  });

  it("只请求缺失项，已有真图标的应用被跳过", async () => {
    const h = harness();
    // Seed through the real flow with names this test owns (the module-level
    // icon cache persists across tests in this file): VSCode resolves on the
    // first report, so the second report must only request Zed.exe.
    inv.mockResolvedValueOnce({ "VSCode.exe": "data:image/png;base64,REAL" });
    ingestAppIcons(h.setIcons, ["VSCode.exe"]);
    await tick();
    inv.mockResolvedValueOnce({ "Zed.exe": "data:image/png;base64,Z" });
    ingestAppIcons(h.setIcons, ["VSCode.exe", "Zed.exe"]);
    await tick();
    expect(inv).toHaveBeenLastCalledWith("get_app_icons", {
      apps: ["Zed.exe"],
    });
    expect(h.state["VSCode.exe"]).toBe("data:image/png;base64,REAL");
    expect(h.state["Zed.exe"]).toBe("data:image/png;base64,Z");
  });

  it("共享请求去重且在途名字数量有界，空缺项以后仍可重试", async () => {
    const h = harness();
    let finish: (icons: Record<string, string>) => void = () => {};
    inv.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    const names = Array.from(
      { length: MAX_ICON_CACHE_ENTRIES + 1 },
      (_, i) => `app${i}.exe`,
    );
    ingestAppIcons(h.setIcons, names);
    ingestAppIcons(h.setIcons, names);
    expect(inv).toHaveBeenCalledTimes(1);
    expect(inv).toHaveBeenLastCalledWith("get_app_icons", {
      apps: names.slice(0, MAX_ICON_CACHE_ENTRIES),
    });
    expect(Object.keys(h.state)).toHaveLength(MAX_ICON_CACHE_ENTRIES);
    finish({});
    await tick();
    inv.mockResolvedValueOnce({
      [names.at(-1)!]: "data:image/png;base64,LAST",
    });
    ingestAppIcons(h.setIcons, names);
    await tick();
    expect(h.state[names.at(-1)!]).toBe("data:image/png;base64,LAST");
    expect(Object.keys(h.state)).toHaveLength(MAX_ICON_CACHE_ENTRIES);
  });

  it("clear 后旧请求不重新填充，大小写响应仍映射到调用方名称", async () => {
    const h = harness();
    let finish: (icons: Record<string, string>) => void = () => {};
    inv.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    ingestAppIcons(h.setIcons, ["Mixed.EXE"]);
    clearAppIconMemoryCache();
    finish({ "mixed.exe": "data:image/png;base64,OLD" });
    await tick();
    expect(h.state["Mixed.EXE"]).toBe("");
    inv.mockResolvedValueOnce({ "mixed.exe": "data:image/png;base64,NEW" });
    ingestAppIcons(h.setIcons, ["Mixed.EXE"]);
    await tick();
    expect(h.state["Mixed.EXE"]).toBe("data:image/png;base64,NEW");
    expect(inv).toHaveBeenCalledTimes(2);
  });
});

describe("ingestAppIcons 并发与取消", () => {
  beforeEach(() => {
    inv.mockReset();
    clearAppIconMemoryCache();
  });

  it("旧请求被取消后仍把解析到的图标应用到共享状态，无需第三次请求", async () => {
    const h = harness();
    let cancelled = false;
    let finish: (icons: Record<string, string>) => void = () => {};
    inv.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    // 请求 A 在途时调用方被取消（例如切换时段导致旧 effect 清理）。
    ingestAppIcons(h.setIcons, ["Race.exe"]);
    cancelled = true;
    // 新请求 B 同时到达：在途去重让 B 跳过该应用，不再发第二次 IPC。
    ingestAppIcons(h.setIcons, ["Race.exe"]);
    expect(inv).toHaveBeenCalledTimes(1);
    expect(h.state["Race.exe"]).toBe("");

    finish({ "Race.exe": "data:image/png;base64,RACE" });
    await tick();
    expect(cancelled).toBe(true);
    expect(h.state["Race.exe"]).toBe("data:image/png;base64,RACE");
    expect(inv).toHaveBeenCalledTimes(1);
  });
});
