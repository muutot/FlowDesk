import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);

describe("待办全局弹窗不依赖当前分组", () => {
  it("新建待办、周回顾、筛选编辑、清空已完成与删除确认挂载在根层", () => {
    const listBranchEnd = page.lastIndexOf("        </Panel>");
    const detailPortal = page.indexOf(
      "      {detail &&\n        createPortal(",
    );
    expect(listBranchEnd).toBeGreaterThan(0);
    expect(detailPortal).toBeGreaterThan(listBranchEnd);
    const mounts = [
      '{dialog?.kind === "create" && (',
      '{dialog?.kind === "review" && (',
      '{dialog?.kind === "filter-editor" && (',
      "{clearDoneDialog}",
      "{pendingDelete && (",
    ];
    for (const mount of mounts) {
      const at = page.indexOf(mount);
      expect(at, mount).toBeGreaterThan(listBranchEnd);
      expect(at, mount).toBeLessThan(detailPortal);
    }
    expect(page.match(/<TodoModal/g) ?? []).toHaveLength(3);
  });

  it("清单通过同一动作打开周回顾", () => {
    expect(page).toContain("type TodoDialog =");
    expect(page).toContain('| { kind: "create" }');
    expect(page).toContain('| { kind: "review" }');
    expect(page).toContain('| { kind: "filter-editor" }');
    expect(page).toContain('| { kind: "clear-done" }');
    expect(page).toContain('| { kind: "delete"; id: string }');
    expect(
      page.match(/onClick=\{\(\) => setDialog\(\{ kind: "review" \}\)\}/g) ??
        [],
    ).toHaveLength(1);
    expect(page).not.toContain("todo-workbench-review");
  });

  it("有子项删除先请求确认，确认后再删除整棵子树", () => {
    expect(page).toContain(
      'hasChildren && !(dialog?.kind === "delete" && dialog.id === item.id)',
    );
    expect(page).toContain('setDialog({ kind: "delete", id: item.id })');
    expect(page).toContain("onDelete={deleteItem}");
    expect(page).toContain("onConfirm={() => deleteItem(pendingDelete)}");
    expect(page).toContain(
      'if (itemsLoaded && dialog?.kind === "delete" && !byId.has(dialog.id))',
    );
  });

  it("新建和编辑筛选都真正打开筛选编辑器", () => {
    expect(page).toContain("onClick={() => openFilterEditor()}");
    expect(page).toContain("onClick={() => openFilterEditor(activeFilter)}");
    expect(page).toContain('setDialog({ kind: "filter-editor" })');
  });

  it("弹窗打开时快捷键守卫使用单一状态且不存在旧布尔量", () => {
    expect(page).toContain("if (detail || dialog) return;");
    for (const legacy of [
      "reviewOpen",
      "deleteId",
      "clearDoneOpen",
      "filterEditorOpen",
    ]) {
      expect(page).not.toMatch(new RegExp(`\\b${legacy}\\b`));
    }
  });
});
