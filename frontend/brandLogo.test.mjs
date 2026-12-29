import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { appSource } from "./appSource.mjs";

const publicLogo = readFileSync(
  new URL("../public/static/svg/logo_monitor.svg", import.meta.url),
  "utf8",
);
const bundledLogo = readFileSync(
  new URL("../static/svg/logo_monitor.svg", import.meta.url),
  "utf8",
);
const floatingSource = readFileSync(
  new URL("./FloatingOverview.tsx", import.meta.url),
  "utf8",
);
const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");

describe("FlowDesk 品牌图标", () => {
  it("前端资源与桌面打包资源使用同一个当前 logo", () => {
    expect(publicLogo).toBe(bundledLogo);
    expect(publicLogo).toContain('id="flow"');
    expect(publicLogo).toContain("#BB86FC");
    expect(publicLogo).toContain("#03DAC6");
  });

  it("主窗口、悬浮面板和 favicon 都引用同一个 logo", () => {
    expect(appSource).toContain('className="brand-mark-icon"');
    expect(appSource).toContain('src="/static/svg/logo_monitor.svg"');
    expect(floatingSource).toContain('className="floating-brand-mark-icon"');
    expect(floatingSource).toContain('src="/static/svg/logo_monitor.svg"');
    expect(html).toContain('href="/static/svg/logo_monitor.svg"');
  });
});
