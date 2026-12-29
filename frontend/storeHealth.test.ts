import { describe, expect, it } from "vitest";
import {
  formatStoreHealthWarning,
  isStoreUnhealthy,
  storeHealthWarnings,
} from "./storeHealth";
import { todoPageSource as page } from "./todoPageSource.mjs";
import serviceSource from "./service/storeHealth.ts?raw";
import typesSource from "./types.ts?raw";

const todosPath = "C:\\Users\\demo\\AppData\\Roaming\\flowdesk\\todos.json";
const meetingsPath =
  "C:\\Users\\demo\\AppData\\Roaming\\flowdesk\\meetings.json";

describe("storeHealthWarnings", () => {
  it("健康 store 与演示空列表不产生告警", () => {
    expect(
      storeHealthWarnings([
        {
          path: todosPath,
          read_only: false,
          load_error: null,
          quarantined_to: null,
        },
        {
          path: meetingsPath,
          read_only: false,
          load_error: null,
          quarantined_to: null,
        },
      ]),
    ).toEqual([]);
    expect(storeHealthWarnings([])).toEqual([]);
    expect(
      isStoreUnhealthy({
        path: todosPath,
        read_only: false,
        load_error: null,
        quarantined_to: null,
      }),
    ).toBe(false);
  });

  it("只读 store 的告警包含文件路径与导入备份/恢复快照方式", () => {
    const warnings = storeHealthWarnings([
      {
        path: todosPath,
        read_only: true,
        load_error: "待办文件无法读取（access denied），已暂停写入以保护原文件",
        quarantined_to: null,
      },
    ]);
    expect(warnings).toHaveLength(1);
    expect(warnings[0].label).toBe("待办数据");
    expect(warnings[0].path).toBe(todosPath);
    expect(warnings[0].quarantinedTo).toBeNull();
    const text = formatStoreHealthWarning(warnings[0]);
    expect(text).toContain("已暂停写入");
    expect(text).toContain(todosPath);
    expect(text).toContain("导入备份");
    expect(text).toContain("恢复清单快照");
    expect(text).toContain("修复或移走");
  });

  it("版本不支持时说明版本与升级方式而不当作损坏文件", () => {
    const warnings = storeHealthWarnings([
      {
        path: meetingsPath,
        read_only: true,
        load_error: "meetings.json 版本 5 不受支持（本程序支持 1–4）",
        quarantined_to: null,
      },
    ]);
    expect(warnings).toHaveLength(1);
    expect(warnings[0].label).toBe("会议数据");
    const text = formatStoreHealthWarning(warnings[0]);
    expect(text).toContain("版本不受支持");
    expect(text).toContain("版本 5 不受支持");
    expect(text).toContain(meetingsPath);
    expect(text).toContain("升级");
    expect(text).not.toContain(".bad");
  });

  it("已隔离 store 的告警包含原路径、.bad 路径与恢复提示", () => {
    const bad = `${todosPath}.bad`;
    const warnings = storeHealthWarnings([
      {
        path: todosPath,
        read_only: false,
        load_error: "待办文件内容无法解析（expected value），损坏内容已改名保留",
        quarantined_to: bad,
      },
    ]);
    expect(warnings).toHaveLength(1);
    expect(warnings[0].quarantinedTo).toBe(bad);
    expect(
      isStoreUnhealthy({
        path: todosPath,
        read_only: false,
        load_error: null,
        quarantined_to: bad,
      }),
    ).toBe(true);
    const text = formatStoreHealthWarning(warnings[0]);
    expect(text).toContain(todosPath);
    expect(text).toContain(bad);
    expect(text).toContain("已隔离到");
    expect(text).toContain("隔离文件");
    expect(text).toContain("导入备份");
    expect(text).toContain("恢复清单快照");
  });

  it("会议 .bad.N 隔离路径与修复/移走恢复提示同样映射", () => {
    const bad = `${meetingsPath}.bad.1`;
    const warnings = storeHealthWarnings([
      {
        path: meetingsPath,
        read_only: false,
        load_error: "会议文件内容无效（bad），损坏内容已改名保留",
        quarantined_to: bad,
      },
    ]);
    expect(warnings).toHaveLength(1);
    expect(warnings[0].label).toBe("会议数据");
    const text = formatStoreHealthWarning(warnings[0]);
    expect(text).toContain(meetingsPath);
    expect(text).toContain(bad);
    expect(text).toContain("修复或移走");
    expect(text).toContain("重启应用");
  });
});

describe("get_store_health 前端接线与常驻警告条", () => {
  it("types.ts 定义 StoreHealth 形状", () => {
    const start = typesSource.indexOf("export type StoreHealth = {");
    expect(start).toBeGreaterThan(-1);
    const body = typesSource.slice(start, typesSource.indexOf("};", start));
    expect(body).toContain("path: string;");
    expect(body).toContain("read_only: boolean;");
    expect(body).toContain("load_error: string | null;");
    expect(body).toContain("quarantined_to: string | null;");
  });

  it("service.ts 桌面端调用 get_store_health，浏览器演示返回安全空列表", () => {
    expect(serviceSource).toContain("StoreHealth,");
    const start = serviceSource.indexOf(
      "export async function getStoreHealth(): Promise<StoreHealth[]>",
    );
    expect(start).toBeGreaterThan(-1);
    const body = serviceSource.slice(
      start,
      serviceSource.indexOf("\n}\n", start),
    );
    expect(body).toContain("if (!desktop) return [];");
    expect(body).toContain('invoke<StoreHealth[]>("get_store_health")');
  });

  it("TodoPage reload 获取健康状态并渲染不可关闭的常驻警告条", () => {
    const reloadStart = page.indexOf("const reload = useCallback(async");
    const reloadEnd = page.indexOf("const reloadMeetings", reloadStart);
    const reload = page.slice(reloadStart, reloadEnd);
    expect(reload).toContain("service.getStoreHealth()");
    expect(reload).toContain("storeHealthWarnings(healthResult.value)");
    expect(reload).toContain("setStoreWarnings(");
    expect(page).toContain(
      "const [storeWarnings, setStoreWarnings] = useState<StoreHealthWarning[]>([]);",
    );
    const bannerStart = page.indexOf("storeWarnings.map((warning) => (");
    expect(bannerStart).toBeGreaterThan(-1);
    const banner = page.slice(bannerStart, page.indexOf("))}", bannerStart));
    expect(banner).toContain('className="error-banner"');
    expect(banner).toContain('role="alert"');
    expect(banner).toContain("formatStoreHealthWarning(warning)");
    expect(banner).not.toContain("<button");
    // The persistent bar is separate from the dismissible error banner.
    expect(bannerStart).toBeLessThan(page.indexOf("{error && (", bannerStart));
  });
});
