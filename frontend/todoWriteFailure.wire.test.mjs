import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const detailSource = todoDetailSource;
const detailFile = read("./TodoDetail.tsx");
const progressHook = read("./useTodoProgressEditor.ts");
const subsHook = read("./useTodoDetailSubs.ts");
const meetingHook = read("./useTodoMeetingLinks.ts");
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
      detailFile,
      "const run = async (",
      "const validateDraft",
    );
    expect(run).toContain("): Promise<boolean> => {");
    expect(run).toContain("onBusyChange?.(true);");
    expect(run).toContain("onBusyChange?.(false);");
    expect(run).toContain("setError(String(e));");
    expect(run).toContain("onError?.(String(e));");
    expect(run).toContain("return true;");
    expect(run).toContain("return false;");
    const changedCatch = run.indexOf("catch (changedError)");
    expect(changedCatch).toBeGreaterThan(
      run.indexOf("await onChanged(scope);"),
    );
    const changedBlock = run.slice(
      changedCatch,
      run.indexOf("return true;", changedCatch),
    );
    expect(changedBlock).toContain("setError(String(changedError));");
    expect(changedBlock).toContain("onError?.(String(changedError));");
    expect(changedBlock).not.toContain("return false;");
    expect(detailSource).toContain("onBusyChange?: (busy: boolean) => void;");
    expect(detailSource).toContain("onError?: (message: string) => void;");
  });

  it("addProgress/addSub/saveProgressEdit/saveChildEdit 只在成功分支清理输入或编辑态", () => {
    const addProgress = sliceBetween(
      progressHook,
      "const addProgress = () => {",
      "const startProgressEdit =",
    );
    expect(addProgress.slice(addProgress.indexOf("void run("))).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) setProgressDraft\(""\);\s*\}\);/,
    );

    const addSub = sliceBetween(
      subsHook,
      "const addSub = () => {",
      "const startSubTarget =",
    );
    expect(addSub.slice(addSub.indexOf("void run("))).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) setSubDraft\(""\);\s*\}\);/,
    );

    const saveProgress = sliceBetween(
      progressHook,
      "const saveProgressEdit = (index: number) => {",
      "const deleteProgress =",
    );
    expect(saveProgress.slice(saveProgress.indexOf("void run("))).toMatch(
      /\.then\(\s*\(ok\) => \{\s*if \(ok\) \{\s*setEditingProgress\(null\);\s*setProgressEditDraft\(""\);/,
    );

    const saveChild = sliceBetween(
      subsHook,
      "const saveChildEdit = (child: TodoItem) => {",
      "return {",
    );
    expect(saveChild).toContain("if (title === child.title) {");
    expect(saveChild).toContain("setEditingChildId(null);");
    const childRun = saveChild.indexOf("void run(");
    expect(childRun).toBeGreaterThan(-1);
    expect(
      saveChild.slice(0, childRun).match(/setEditingChildId\(null\)/g) ?? [],
    ).toHaveLength(1);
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
    const closeStart = detailSource.indexOf('aria-label="关闭详情"');
    const closeButton = detailSource.slice(
      closeStart,
      detailSource.indexOf("</button>", closeStart),
    );
    expect(closeButton).toContain("disabled={busy}");
    expect(closeButton).toContain("onClick={requestClose}");

    const escapeClose = sliceBetween(
      detailFile,
      'if (action === "cancel-progress-edit") {',
      'if (e.key === "ArrowUp" || e.key === "ArrowDown") {',
    );
    expect(escapeClose).toContain("requestClose();");
    expect(escapeClose).not.toContain("onClose();");

    const prevStart = detailSource.indexOf('aria-label="上一个待办"');
    const prevButton = detailSource.slice(
      prevStart,
      detailSource.indexOf("</button>", prevStart),
    );
    expect(prevButton).toContain("disabled={busy || !canNavigatePrev}");
    expect(prevButton).toContain(
      "onClick={() => requestLeave(() => onNavigate(-1))}",
    );
    expect(prevButton).not.toContain("if (busy) return;");

    const nextStart = detailSource.indexOf('aria-label="下一个待办"');
    const nextButton = detailSource.slice(
      nextStart,
      detailSource.indexOf("</button>", nextStart),
    );
    expect(nextButton).toContain("disabled={busy || !canNavigateNext}");
    expect(nextButton).toContain(
      "onClick={() => requestLeave(() => onNavigate(1))}",
    );
    expect(nextButton).not.toContain("if (busy) return;");

    const keyActionStart = detailSource.indexOf(
      "const action = resolveDetailKeyAction({",
    );
    const keyAction = detailSource.slice(
      keyActionStart,
      detailSource.indexOf("});", keyActionStart),
    );
    expect(keyAction).toContain("busy,");
    expect(keyAction).not.toContain("dirty,");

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

  it("未保存草稿的所有离开入口共用同一个离开守卫", () => {
    const leave = sliceBetween(
      detailFile,
      "const requestLeave = (",
      "const run = async (",
    );
    expect(leave).toContain("resolveDetailLeave({ dirty, busy }");
    expect(leave).toContain("window.confirm(DETAIL_UNSAVED_CONFIRM)");
    expect(leave).toContain(
      "const requestClose = () => requestLeave(onClose);",
    );
    expect(leave).toContain("const requestOpenChild = (child: TodoItem) =>");
    expect(leave).toContain("requestLeave(() => onOpenChild(child))");
    expect(leave).toContain(
      "const requestOpenMeeting = (meeting: MeetingItem, occurrenceDate: string) =>",
    );
    expect(leave).toContain(
      "requestLeave(() => onOpenMeeting(meeting, occurrenceDate))",
    );
    expect(leave).toContain(
      "useImperativeHandle(ref, () => ({ requestClose }))",
    );

    const parentStart = detailSource.indexOf('className="todo-parent-link"');
    const parentButton = detailSource.slice(
      parentStart,
      detailSource.indexOf("</button>", parentStart),
    );
    expect(parentButton).toContain(
      "onClick={() => requestLeave(() => onOpenParent(parent))}",
    );
    expect(detailFile).toContain("onOpenChild={requestOpenChild}");
    expect(detailFile).toContain("onOpenMeeting={requestOpenMeeting}");

    const overlayStart = page.indexOf("<TodoDetailOverlay");
    const detailStart = page.indexOf("<TodoDetail", overlayStart + 1);
    const overlayTag = page.slice(overlayStart, detailStart);
    expect(overlayTag).toContain(
      "onClose={() => detailRef.current?.requestClose()}",
    );
    const detailTag = page.slice(detailStart, page.indexOf(">", detailStart));
    expect(detailTag).toContain("ref={detailRef}");
    expect(page).toContain("const detailRef = useRef<TodoDetailHandle>(null);");
  });

  it("会议关联确认同样上报忙碌与错误到页面", () => {
    const confirm = sliceBetween(
      meetingHook,
      "const confirmMeetingLinks = async () => {",
      "return {",
    );
    expect(confirm).toContain("onBusyChange?.(true);");
    expect(confirm).toContain("onBusyChange?.(false);");
    expect(confirm).toContain("onError?.(String(caught));");
    expect(confirm).toContain("setMeetingPickerError(String(caught));");
  });
});
