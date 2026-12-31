import { describe, expect, it } from "vitest";
import {
  initialNetworkReportState,
  networkReportKey,
  networkReportLoadStarted,
  networkReportRejected,
  networkReportResolved,
  networkReportSnapshotFor,
} from "./networkReportState";
import { demoNetworkReport } from "./networkDemo";
import { getNetworkReport } from "./service/network";

const RANGE = { start: "2026-12-20", end: "2026-12-26" };

describe("网络报表请求状态", () => {
  it("请求失败清空已加载的报告并保留错误信息", () => {
    const key = networkReportKey(RANGE, false);
    let state = networkReportLoadStarted(initialNetworkReportState(), key);
    state = networkReportResolved(
      state,
      key,
      demoNetworkReport(RANGE.start, RANGE.end),
    );
    expect(state.report).not.toBeNull();

    const failed = networkReportRejected(state, key, new Error("数据库不可用"));
    expect(failed.report).toBeNull();
    expect(failed.error).toContain("数据库不可用");
    expect(failed.loading).toBe(false);
    expect(networkReportSnapshotFor(failed, key)).toEqual({
      report: null,
      error: "Error: 数据库不可用",
      loading: false,
    });
  });

  it("演示切到实时立即隐藏演示数据，非桌面请求被拒绝后不显示演示报告", async () => {
    const demoKey = networkReportKey(RANGE, true);
    const liveKey = networkReportKey(RANGE, false);
    let state = networkReportLoadStarted(initialNetworkReportState(), demoKey);
    state = networkReportResolved(
      state,
      demoKey,
      demoNetworkReport(RANGE.start, RANGE.end),
    );
    expect(state.report).not.toBeNull();

    // Before effects run the new key must not expose the demo snapshot.
    expect(networkReportSnapshotFor(state, liveKey)).toEqual({
      report: null,
      error: "",
      loading: true,
    });
    state = networkReportLoadStarted(state, liveKey);
    expect(state.report).toBeNull();
    expect(state.loading).toBe(true);

    // In a browser non-demo fetch is rejected; the transition keeps no report
    // and never resurrects the demo fixture.
    await expect(
      getNetworkReport(RANGE.start, RANGE.end, false),
    ).rejects.toThrow("请在 Tauri 桌面端");
    try {
      state = networkReportResolved(
        state,
        liveKey,
        await getNetworkReport(RANGE.start, RANGE.end, false),
      );
    } catch (error) {
      state = networkReportRejected(state, liveKey, error);
    }
    expect(state.report).toBeNull();
    expect(state.error).toContain("请在 Tauri 桌面端");
    expect(networkReportSnapshotFor(state, liveKey).report).toBeNull();

    // A late response for the old demo key is ignored.
    expect(
      networkReportResolved(
        state,
        demoKey,
        demoNetworkReport(RANGE.start, RANGE.end),
      ).report,
    ).toBeNull();
  });
});
