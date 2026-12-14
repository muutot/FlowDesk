import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("保存筛选接线", () => {
  it("筛选设置只存储于本地视图偏好", () => {
    expect(page).toContain('from "./savedFilters"');
    expect(page).toContain("TODO_FILTER_KEY");
    expect(page).toContain("parseSavedFilters(localStorage.getItem");
    expect(page).toContain("matchesSavedFilter(activeFilter");
    expect(page).toContain('ariaLabel="保存的筛选"');
    expect(page).toContain('aria-label="新建保存筛选"');
    expect(css).toContain(".todo-filter-active {");
    expect(css).toContain(".todo-filter-dialog {");
  });
});
