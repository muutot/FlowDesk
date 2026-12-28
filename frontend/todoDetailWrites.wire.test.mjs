import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const detail = read("./TodoDetail.tsx");
const todos = read("./todos.ts");

function sliceBetween(text, startMarker, endMarker) {
  const start = text.indexOf(startMarker);
  const end = text.indexOf(endMarker, start + startMarker.length);
  if (start < 0 || end < 0)
    throw new Error(`markers not found: ${startMarker} -> ${endMarker}`);
  return text.slice(start, end);
}

describe("详情写操作成功后才清空输入并校验子项上限", () => {
  it("run 只在写入成功后返回 true，刷新失败单独报错", () => {
    const run = sliceBetween(
      detail,
      "const run = async (",
      "const toggleMeetingLink",
    );
    expect(run).toContain("): Promise<boolean> => {");
    expect(run).toContain("await fn();");
    expect(run).toContain("await onChanged(scope);");
    expect(run).toContain("return true;");
    expect(run).toContain("return false;");
    const changedCatch = run.indexOf("catch (changedError)");
    expect(changedCatch).toBeGreaterThan(run.indexOf("await onChanged(scope);"));
    expect(
      run.slice(changedCatch, run.indexOf("return true;", changedCatch)),
    ).not.toContain("return false;");
    const fnCatch = run.lastIndexOf("catch (e)");
    expect(fnCatch).toBeGreaterThan(run.indexOf("return true;"));
    expect(run.indexOf("return false;", fnCatch)).toBeGreaterThan(fnCatch);
  });

  it("addProgress 只在 run 成功分支清空进展草稿", () => {
    const addProgress = sliceBetween(
      detail,
      "const addProgress = () => {",
      "const addSub = () => {",
    );
    const runStart = addProgress.indexOf("void run(");
    expect(runStart).toBeGreaterThan(-1);
    expect(addProgress.slice(0, runStart)).not.toContain("setProgressDraft");
    expect(addProgress.slice(runStart)).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) setProgressDraft\(""\);\s*\}\);/,
    );
    expect(addProgress.match(/setProgressDraft\(""\)/g) ?? []).toHaveLength(1);
  });

  it("addSub 在直接子项达到 100 时拒绝并禁用输入与提交，成功后才清空草稿", () => {
    expect(todos).toContain("export const TODO_MAX_CHILDREN = 100;");
    expect(todos).toContain(
      'export const TODO_TOO_MANY_CHILDREN_ERROR = "同一父待办下最多 100 个子项";',
    );
    expect(detail).toContain("const subTargetDirectCount = subTargetNode");
    expect(detail).toContain("subTargetNode.children.length");
    expect(detail).toContain("stats.total;");
    expect(detail).toContain(
      "const subTargetFull = subTargetDirectCount >= TODO_MAX_CHILDREN;",
    );
    expect(detail).toContain(
      "const subTargetAcceptsChildren = subParentCanAdd && !subTargetFull;",
    );
    expect(detail).toContain("disabled={!subTargetAcceptsChildren}");
    expect(detail).toContain(
      "busy || !subDraft.trim() || !subTargetAcceptsChildren",
    );
    expect(detail).toContain("? TODO_TOO_MANY_CHILDREN_ERROR");

    const addSub = sliceBetween(
      detail,
      "const addSub = () => {",
      "const startProgressEdit =",
    );
    expect(addSub).toContain("if (subTargetFull) {");
    expect(addSub).toContain("setError(TODO_TOO_MANY_CHILDREN_ERROR);");
    const runStart = addSub.indexOf("void run(");
    expect(runStart).toBeGreaterThan(-1);
    expect(addSub.slice(0, runStart)).not.toContain("setSubDraft");
    expect(addSub.slice(runStart)).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) setSubDraft\(""\);\s*\}\);/,
    );
    expect(addSub.match(/setSubDraft\(""\)/g) ?? []).toHaveLength(1);
  });

  it("saveProgressEdit 缺失条目先清编辑态，更新成功后退出编辑，失败保留草稿", () => {
    const saveProgress = sliceBetween(
      detail,
      "const saveProgressEdit = (index: number) => {",
      "const deleteProgress =",
    );
    expect(saveProgress).toContain("const current = item.progress[index];");
    expect(saveProgress).toContain("if (!current) {");
    expect(saveProgress).toContain("if (text === current.text) {");
    const runStart = saveProgress.indexOf("void run(");
    expect(runStart).toBeGreaterThan(-1);
    const beforeRun = saveProgress.slice(0, runStart);
    expect(beforeRun.match(/return;/g) ?? []).toHaveLength(3);
    const update = saveProgress.slice(runStart);
    expect(update).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) \{\s*setEditingProgress\(null\);\s*setProgressEditDraft\(""\);\s*\}\s*\},?\s*\);/,
    );
    expect(saveProgress.match(/setEditingProgress\(null\)/g) ?? []).toHaveLength(
      3,
    );
    expect(saveProgress.match(/setProgressEditDraft\(""\)/g) ?? []).toHaveLength(
      2,
    );
  });

  it("详情截止草稿与时长校验使用共享 helper，非整数时长不会进入 patch 保存", () => {
    expect(detail).toContain("const due = normalizeDueDraft(date, time);");
    expect(detail).toContain("due_date: due.date,");
    expect(detail).toContain("due_time: due.time,");
    expect(detail).toContain(
      "const durationError = validateTodoDuration(draft.duration_minutes);",
    );
    expect(detail).toContain("if (durationError) return durationError;");
  });
});
