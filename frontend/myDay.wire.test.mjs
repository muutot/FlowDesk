import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);
const workbench = fs.readFileSync(
  new URL("./TodoWorkbench.tsx", import.meta.url),
  "utf8",
);
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("我的今天接线", () => {
  it("本地选择只写入 localStorage，演示模式不写", () => {
    expect(page).toContain('from "./myDay"');
    expect(page).toContain(
      "parseMyDayState(localStorage.getItem(TODO_MY_DAY_KEY))",
    );
    expect(page).toContain(
      "localStorage.setItem(TODO_MY_DAY_KEY, formatMyDayState(next))",
    );
    expect(page).toContain("if (service.todosDemo) return;");
    expect(page).toContain("reconcileMyDay(myDay, items)");
    expect(page).toContain("toggleMyDaySelection(myDayView.state, item.id)");
  });

  it("工作台显示今天与昨日待整理，四个页签保持不变", () => {
    expect(workbench).toContain('title="我的今天"');
    expect(workbench).toContain('eyebrow="MY TODAY"');
    expect(workbench).toContain('title="昨日待整理"');
    expect(workbench).toContain('eyebrow="CARRY OVER"');
    expect(workbench).toContain("aria-label={`加入今天：${item.title}`}");
    expect(workbench).toContain("onToggleFocus?.(item.id)");
    expect(page).toContain(
      'type TodoTab = "workbench" | "calendar" | "quadrants" | "list"',
    );
    expect(css).toContain(".todo-my-day-grid {");
    expect(css).toContain(".todo-my-day-actions {");
  });

  it("新功能不引入计时器、订阅或动画", () => {
    expect(workbench).not.toContain("setInterval");
    expect(workbench).not.toContain("addEventListener");
    expect(workbench).not.toContain("animate(");
    expect(workbench).not.toContain("useEffect");
  });
});
