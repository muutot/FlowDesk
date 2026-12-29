import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (relative) =>
  fs.readFileSync(new URL(relative, import.meta.url), "utf8");

const app = read("./StartupSettings.tsx");
const desktop = read("./useDesktopSettings.ts");

describe("提醒设置持久化", () => {
  it("提醒滑块在指针抬起、键盘与失焦时都提交", () => {
    const slider = app.slice(
      app.indexOf('aria-label="提前提醒分钟数"'),
      app.indexOf("</Panel>", app.indexOf('aria-label="提前提醒分钟数"')),
    );
    expect(slider).toContain("onChange={(e) => {");
    expect(slider).toContain("onPointerUp={() => commitReminders(reminders)}");
    expect(slider).toContain("onKeyUp={() => commitReminders(reminders)}");
    expect(slider).toContain("onBlur={() => commitReminders(reminders)}");
    expect(slider).not.toContain("service.setReminderSettings");
  });

  it("共享 commitReminders 先与已保存 ref 比较再去重保存", () => {
    const commit = desktop.slice(
      desktop.indexOf("const commitReminders = ("),
      desktop.indexOf("return {", desktop.indexOf("const commitReminders = (")),
    );
    expect(commit).toContain("const saved = savedRemindersRef.current;");
    expect(commit).toMatch(
      /saved\.enabled === next\.enabled &&\s*saved\.lead_minutes === next\.lead_minutes/,
    );
    expect(commit).toContain("service.setReminderSettings(");
    expect(commit).toContain("savedRemindersRef.current = updated;");
    expect(commit).toContain("setReminders(updated);");
  });

  it("加载与开关路径同步最近一次已保存的设置", () => {
    const load = desktop.slice(
      desktop.indexOf("service\n      .getReminderSettings()"),
      desktop.indexOf("service\n      .getPanelPlacement()"),
    );
    expect(load).toContain("savedRemindersRef.current = settings;");
    expect(load).toContain("setReminders(settings);");
    expect(load).toContain("setRemindersReady(true);");
    const toggle = app.slice(
      app.indexOf('aria-label="桌面提醒"'),
      app.indexOf('aria-label="提前提醒分钟数"'),
    );
    expect(toggle).toContain("commitReminders(");
    expect(toggle).toContain("enabled: !reminders.enabled");
    expect(toggle).toContain('"已关闭桌面提醒"');
    expect(toggle).toContain('"已开启桌面提醒"');
    expect(toggle).not.toContain("service.setReminderSettings");
  });

  it("提醒设置文案同时说明待办截止与会议开始", () => {
    expect(app).toContain('title="待办与会议提醒"');
    expect(app).toContain("待办截止或会议开始时");
    expect(app).toContain("周期会议会在每次开始时提醒");
    expect(app).toContain("在待办截止或会议开始前");
  });
});
