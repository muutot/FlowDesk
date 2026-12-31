import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { todoPageSource } from "./todoPageSource.mjs";

const page = todoPageSource;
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

  it("新建筛选走草稿工厂，保存经纯函数校验，删除按钮只针对已保存 ID", () => {
    expect(page).toContain("createSavedFilterDraft");
    expect(page).toContain("saveSavedFilter(savedFilters, filterDraft)");
    expect(page).not.toContain("resetFilterDraft");
    expect(page).toMatch(/onClick=\{\(\) => openFilterEditor\(\)\}/);
    expect(page).toMatch(
      /filterDraft\.id\.trim\(\) !== ""\s*&&\s*savedFilters\.some\(/,
    );
  });

  it("筛选、新建待办与周回顾弹窗挂到 body 的视口级遮罩，不被面板裁剪", () => {
    expect(page).toContain("function TodoModal(");
    expect(page).toContain("createPortal(");
    expect(page).toContain("document.body,");
    expect(page).toContain('role="dialog"');
    expect(page).toContain('aria-modal="true"');
    expect((page.match(/<TodoModal/g) ?? []).length).toBe(4);
    expect(page).toContain('className="todo-filter-dialog"');
    expect(page).toContain('className="todo-review-dialog"');
    expect(page).toContain('className="todo-create-dialog"');
    const backdrop =
      css.match(/\.todo-filter-backdrop\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(backdrop).toContain("position: fixed");
    expect(backdrop).toContain("inset: 0");
    expect(backdrop).toContain("z-index: 60");
    expect(backdrop).toContain("backdrop-filter:");
    expect(css).toMatch(
      /\.todo-filter-dialog\s*\{[^}]*max-height:\s*calc\(100vh - 48px\)/,
    );
    expect(css).toMatch(/\.todo-filter-dialog\s*\{[^}]*overflow-y:\s*auto/);
  });

  it("弹窗焦点、Esc 与下拉菜单互不抢占", () => {
    expect(page).toContain("initialFocusRef={filterNameRef}");
    expect(page).toContain("if (previous?.isConnected) previous.focus();");
    expect(page).toContain(
      'if (event.key !== "Escape" || event.defaultPrevented)',
    );
    expect(page).toContain('window.addEventListener("keydown", onKey)');
    expect(page).not.toContain(
      'window.addEventListener("keydown", onKey, true)',
    );
  });

  it("条件行对齐且选中态可见", () => {
    const name = css.match(/\.todo-filter-name\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(name).toContain("flex-direction: column");
    const selected =
      css.match(/\.todo-filter-match button\.selected\s*\{([^}]*)\}/)?.[1] ??
      "";
    expect(selected).toContain("color: var(--selected-text)");
    expect(selected).toContain("border-color: var(--selected-edge)");
    expect(selected).toContain("background: var(--selected-bg)");
    const condition =
      css.match(/\.todo-filter-condition\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(condition).toContain("grid-template-columns:");
    expect(condition).toContain("34px");
    expect(css).toMatch(
      /\.todo-filter-condition \.app-sort-box\s*\{[^}]*width:\s*100%/,
    );
    expect(css).toMatch(
      /\.todo-filter-condition \.app-sort-trigger\s*\{[^}]*width:\s*100%/,
    );
    expect(css).toContain(".todo-filter-condition.no-value {");
    expect(css).toMatch(
      /\.todo-filter-condition > \.icon-button\s*\{[^}]*width:\s*34px/,
    );
    expect(css).toMatch(
      /\.todo-filter-actions \.todo-filter-delete\s*\{[^}]*margin-right:\s*auto/,
    );
  });
});
