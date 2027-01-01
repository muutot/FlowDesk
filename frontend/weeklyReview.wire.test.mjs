import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { todoPageSource } from "./todoPageSource.mjs";

const page = todoPageSource;
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("周回顾接线", () => {
  it("五步回顾从本地待办计算并显示决定", () => {
    expect(page).toContain('from "./weeklyReview"');
    expect(page).toContain("weeklyReview(items, new Date(), sessions)");
    expect(page).toContain('aria-label="周回顾"');
    expect(page).toContain("recordReviewDecision");
    expect(page).not.toContain("开始五步周回顾");
    expect(page).not.toContain("todo-workbench-review");
    expect(page).toContain("todo-review-open");
    expect(css).toContain(".todo-review-dialog {");
    expect(css).toContain(".todo-review-load {");
  });

  it("每步决定可绑定所选待办对象", () => {
    expect(page).toContain("const [reviewTargetId, setReviewTargetId]");
    expect(page).toContain("targetId: reviewTargetId");
    expect(page).toContain("setReviewTargetId(null)");
    expect(page).toContain("const reviewTargetButton = (target: TodoItem)");
    expect(page).toContain("aria-pressed={selected}");
    expect(page).toContain("回顾对象：${target.title}");
    expect(page).toContain('aria-label="选择本周估时任务"');
    expect(page).toContain("reviewTargets.load");
    expect(page).toContain("todo-review-decision-target");
    expect(css).toContain('.todo-review-target[aria-pressed="true"] {');
  });
});
