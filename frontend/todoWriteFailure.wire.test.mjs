import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { todoPageSource } from "./todoPageSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const detail = read("./TodoDetail.tsx");
const page = todoPageSource;

function sliceBetween(text, startMarker, endMarker) {
  const start = text.indexOf(startMarker);
  const end = text.indexOf(endMarker, start + startMarker.length);
  if (start < 0 || end < 0)
    throw new Error(`markers not found: ${startMarker} -> ${endMarker}`);
  return text.slice(start, end);
}

describe("待办写入失败保留输入并阻止忙碌中关闭", () => {
  it("run 返回布尔并上报忙碌与错误，刷新失败不改变写入成功结果", () => {
    const run = sliceBetween(
      detail,
      "const run = async (",
      "const toggleMeetingLink",
    );
    expect(run).toContain("): Promise<boolean> => {");
    expect(run).toContain("onBusyChange?.(true);");
    expect(run).toContain("onBusyChange?.(false);");
    expect(run).toContain("setError(String(e));");
    expect(run).toContain("onError?.(String(e));");
    expect(run).toContain("return true;");
    expect(run).toContain("return false;");
    const changedCatch = run.indexOf("catch (changedError)");
    expect(changedCatch).toBeGreaterThan(run.indexOf("await onChanged(scope);"));
    const changedBlock = run.slice(
      changedCatch,
      run.indexOf("return true;", changedCatch),
    );
    expect(changedBlock).toContain("setError(String(changedError));");
    expect(changedBlock).toContain("onError?.(String(changedError));");
    expect(changedBlock).not.toContain("return false;");
    expect(detail).toContain("onBusyChange?: (busy: boolean) => void;");
    expect(detail).toContain("onError?: (message: string) => void;");
  });

  it("addProgress/addSub/saveProgressEdit/saveChildEdit 只在成功分支清理输入或编辑态", () => {
    const addProgress = sliceBetween(
      detail,
      "const addProgress = () => {",
      "const addSub = () => {",
    );
    expect(addProgress.slice(addProgress.indexOf("void run("))).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) setProgressDraft\(""\);\s*\}\);/,
    );

    const addSub = sliceBetween(
      detail,
      "const addSub = () => {",
      "const startProgressEdit =",
    );
    expect(addSub.slice(addSub.indexOf("void run("))).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) setSubDraft\(""\);\s*\}\);/,
    );

    const saveProgress = sliceBetween(
      detail,
      "const saveProgressEdit = (index: number) => {",
      "const deleteProgress =",
    );
    expect(saveProgress.slice(saveProgress.indexOf("void run("))).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) \{\s*setEditingProgress\(null\);\s*setProgressEditDraft\(""\);/,
    );

    const saveChild = sliceBetween(
      detail,
      "const saveChildEdit = (child: TodoItem) => {",
      "const finishDrag =",
    );
    expect(saveChild).toContain("if (title === child.title) {");
    expect(saveChild).toContain("setEditingChildId(null);");
    const childRun = saveChild.indexOf("void run(");
    expect(childRun).toBeGreaterThan(-1);
    expect(saveChild.slice(0, childRun).match(/setEditingChildId\(null\)/g) ?? []).toHaveLength(1);
    expect(saveChild.slice(childRun)).toMatch(
      /\.then\(\(ok\) => \{\s*if \(ok\) setEditingChildId\(null\);\s*\}\);/,
    );
  });

  it("清单页行内保存也只在成功后退出编辑态", () => {
    const saveEdit = sliceBetween(
      page,
      "const saveEdit = useCallback(",
      "const pendingDelete",
    );
    expect(saveEdit).toContain("if (title === item.title) {");
    expect(saveEdit.match(/setEditingId\(null\)/g) ?? []).toHaveLength(2);
    const runStart = saveEdit.indexOf("void run(");
    expect(runStart).toBeGreaterThan(-1);
    const beforeRun = saveEdit.slice(0, runStart);
    expect(beforeRun.indexOf("setEditingId(null)")).toBeGreaterThan(
      beforeRun.indexOf("if (title === item.title) {"),
    );
    expect(saveEdit.slice(runStart)).toMatch(
      /\.then\(\(ok\) => \{\s*if \(ok\) setEditingId\(null\);\s*\}\);/,
    );
  });

  it("busy 时关闭按钮、Escape、导航按钮与详情浮层背景点击都被阻止", () => {
    const closeStart = detail.indexOf('aria-label="关闭详情"');
    const closeButton = detail.slice(
      closeStart,
      detail.indexOf("</button>", closeStart),
    );
    expect(closeButton).toContain("disabled={busy}");
    expect(closeButton).toContain("onClick={onClose}");

    expect(detail).toMatch(/if \(busy\) return;\s*onClose\(\);/);

    const prevStart = detail.indexOf('aria-label="上一个待办"');
    const prevButton = detail.slice(
      prevStart,
      detail.indexOf("</button>", prevStart),
    );
    expect(prevButton).toContain("disabled={busy || !canNavigatePrev}");
    expect(prevButton).toContain("if (busy) return;");
    expect(prevButton).toContain("onNavigate(-1);");

    const nextStart = detail.indexOf('aria-label="下一个待办"');
    const nextButton = detail.slice(
      nextStart,
      detail.indexOf("</button>", nextStart),
    );
    expect(nextButton).toContain("disabled={busy || !canNavigateNext}");
    expect(nextButton).toContain("if (busy) return;");
    expect(nextButton).toContain("onNavigate(1);");

    const keyActionStart = detail.indexOf(
      "const action = resolveDetailKeyAction({",
    );
    const keyAction = detail.slice(
      keyActionStart,
      detail.indexOf("});", keyActionStart),
    );
    expect(keyAction).toContain("busy,");
    expect(keyAction).toContain("dirty,");

    const overlay = sliceBetween(
      page,
      "function TodoDetailOverlay(",
      "function TodoModal(",
    );
    expect(overlay).toContain("busy: boolean;");
    expect(overlay).toContain(
      "if (e.target === e.currentTarget && !busy) onClose();",
    );
    expect(page).toContain("busy={detailBusy}");
    expect(page).toContain("onBusyChange={setDetailBusy}");
    expect(page).toContain("onError={onToast}");
    expect(page).toContain("setDetailBusy(false);");
  });

  it("会议关联确认同样上报忙碌与错误到页面", () => {
    const confirm = sliceBetween(
      detail,
      "const confirmMeetingLinks = async () => {",
      "const validateDraft",
    );
    expect(confirm).toContain("onBusyChange?.(true);");
    expect(confirm).toContain("onBusyChange?.(false);");
    expect(confirm).toContain("onError?.(String(caught));");
    expect(confirm).toContain("setMeetingPickerError(String(caught));");
  });
});
