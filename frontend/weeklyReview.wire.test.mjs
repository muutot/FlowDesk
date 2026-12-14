import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("周回顾接线", () => {
  it("五步回顾从本地待办计算并显示决定", () => {
    expect(page).toContain('from "./weeklyReview"');
    expect(page).toContain("weeklyReview(items, new Date())");
    expect(page).toContain('aria-label="周回顾"');
    expect(page).toContain("recordReviewDecision");
    expect(page).toContain("开始五步周回顾");
    expect(css).toContain(".todo-review-dialog {");
    expect(css).toContain(".todo-review-load {");
  });
});
