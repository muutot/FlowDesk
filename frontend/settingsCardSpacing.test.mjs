import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { appSource as app } from "./appSource.mjs";

const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
const startup = readFileSync(
  new URL("./StartupSettings.tsx", import.meta.url),
  "utf8",
);
const settingsPanelRule = styles.match(
  /\.settings-tab-panel\s*\{([^}]+)\}/,
)?.[1];

describe("偏好设置卡片间距", () => {
  it("同一标签页内的多张卡片纵向排列并保留间距", () => {
    expect(settingsPanelRule).toContain("display: flex");
    expect(settingsPanelRule).toContain("flex-direction: column");
    expect(settingsPanelRule).toMatch(/gap:\s*14px/);
  });
  it("启动标签页包含两张独立设置卡片", () => {
    expect(app).toContain('<Panel title="启动与系统" eyebrow="AT LOGIN">');
    expect(startup).toContain(
      'title="待办与会议提醒"\n        eyebrow="REMINDERS"\n        hint=',
    );
  });
});
