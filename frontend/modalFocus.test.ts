import { describe, expect, it } from "vitest";
import { nextTabIndex, restoreModalFocus } from "./modalFocus";
import modalFocusSource from "./modalFocus.ts?raw";
import { todoPageSource as todoPage } from "./todoPageSource.mjs";
import todoMeetingPicker from "./TodoMeetingPicker.tsx?raw";
import todoDeleteDialog from "./TodoDeleteDialog.tsx?raw";
import meetingEditor from "./MeetingEditor.tsx?raw";
import meetingTodoPicker from "./MeetingTodoPicker.tsx?raw";
import { todoDetailSource as todoDetail } from "./todoDetailSource.mjs";

describe("nextTabIndex", () => {
  it("空列表返回 -1", () => {
    expect(nextTabIndex(0, -1, false)).toBe(-1);
    expect(nextTabIndex(0, 0, true)).toBe(-1);
    expect(nextTabIndex(-2, 0, false)).toBe(-1);
  });

  it("Tab 向前移动并在末项回绕到首项", () => {
    expect(nextTabIndex(3, 0, false)).toBe(1);
    expect(nextTabIndex(3, 1, false)).toBe(2);
    expect(nextTabIndex(3, 2, false)).toBe(0);
    expect(nextTabIndex(1, 0, false)).toBe(0);
  });

  it("Shift+Tab 向后移动并在首项回绕到末项", () => {
    expect(nextTabIndex(3, 2, true)).toBe(1);
    expect(nextTabIndex(3, 1, true)).toBe(0);
    expect(nextTabIndex(3, 0, true)).toBe(2);
    expect(nextTabIndex(1, 0, true)).toBe(0);
  });

  it("焦点不在面板内时向前回退首项、向后回退末项", () => {
    expect(nextTabIndex(3, -1, false)).toBe(0);
    expect(nextTabIndex(3, -1, true)).toBe(2);
    expect(nextTabIndex(3, 3, false)).toBe(0);
    expect(nextTabIndex(3, 5, true)).toBe(2);
  });
});

describe("restoreModalFocus", () => {
  it("空目标与已断开的目标不聚焦并返回 false", () => {
    expect(restoreModalFocus(null)).toBe(false);
    let disconnectedFocus = 0;
    expect(
      restoreModalFocus({
        isConnected: false,
        focus: () => {
          disconnectedFocus += 1;
        },
      }),
    ).toBe(false);
    expect(disconnectedFocus).toBe(0);
  });

  it("条件渲染的弹层用 useFocusTrap 只管焦点，不改模态背景 inert 栈", () => {
    expect(modalFocusSource).toContain("export function useFocusTrap(");
    expect(modalFocusSource).toContain("active = true,");
    expect(modalFocusSource).toContain("if (!active) return;");
    expect(modalFocusSource).toContain("}, [active]);");
    const popupHook = modalFocusSource.slice(
      modalFocusSource.indexOf("export function useFocusTrap("),
      modalFocusSource.indexOf("export function useModalFocus("),
    );
    expect(popupHook).not.toContain("openLayers");
    expect(popupHook).not.toContain("applyBackgroundInert");
  });

  it("仍然连接的目标聚焦并返回 true", () => {
    let focused = 0;
    expect(
      restoreModalFocus({
        isConnected: true,
        focus: () => {
          focused += 1;
        },
      }),
    ).toBe(true);
    expect(focused).toBe(1);
    let implicit = 0;
    expect(
      restoreModalFocus({
        focus: () => {
          implicit += 1;
        },
      }),
    ).toBe(true);
    expect(implicit).toBe(1);
  });
});

describe("待办弹窗、详情与会议选择器共用模态焦点契约", () => {
  const sliceBetween = (
    text: string,
    startMarker: string,
    endMarker: string,
  ) => {
    const start = text.indexOf(startMarker);
    const end = text.indexOf(endMarker, start + startMarker.length);
    if (start < 0 || end < 0)
      throw new Error(`markers not found: ${startMarker} -> ${endMarker}`);
    return text.slice(start, end);
  };

  it("TodoModal 与详情浮层接入 useModalFocus", () => {
    expect(todoPage).toContain('from "./modalFocus"');
    const modal = sliceBetween(
      todoPage,
      "function TodoModal(",
      "type TodoListRowProps",
    );
    expect(modal).toContain("useModalFocus(panelRef, initialFocusRef);");
    const overlay = sliceBetween(
      todoPage,
      "function TodoDetailOverlay(",
      "function TodoModal(",
    );
    expect(overlay).toContain("useModalFocus(panelRef, panelRef);");
    expect(overlay).toContain("tabIndex={-1}");
    expect(overlay).toContain("data-popup-host");
  });

  it("待办删除确认通过 TodoModal 挂到 body，不再是 #root 内的原生 dialog", () => {
    expect(todoDeleteDialog).toContain(
      'import { TodoModal } from "./TodoModal";',
    );
    expect(todoDeleteDialog).toContain(
      "<TodoModal aria-label={title} onClose={onCancel}>",
    );
    expect(todoDeleteDialog).not.toContain("<dialog");
    expect(todoDeleteDialog).not.toContain("showModal");
    const modal = sliceBetween(
      todoPage,
      "function TodoModal(",
      "type TodoListRowProps",
    );
    expect(modal).toContain("createPortal(");
    expect(modal).toContain("document.body,");
    expect(modal).toContain('data-modal-layer=""');
    expect(todoPage).toMatch(
      /<TodoDeleteDialog[\s\S]*?onConfirm=\{\(\) => deleteItem\(pendingDelete\)\}/,
    );
  });

  it("周回顾弹窗把初始焦点指向标题而不是关闭按钮", () => {
    expect(todoPage).toContain("initialFocusRef={reviewTitleRef}");
    expect(todoPage).toMatch(
      /<h2 ref=\{reviewTitleRef\} tabIndex=\{-1\}>\s*周回顾\s*<\/h2>/,
    );
  });

  it("会议选择器复用共享焦点 hook 与搜索框初始焦点", () => {
    expect(todoDetail).toContain('from "./modalFocus"');
    const picker = sliceBetween(
      todoMeetingPicker,
      "function MeetingPickerFocus(",
      "export function TodoMeetingPicker",
    );
    expect(picker).toContain("useModalFocus(panelRef, initialFocusRef);");
    expect(todoDetail).toContain("<MeetingPickerFocus");
    expect(todoDetail).toContain("panelRef={meetingPickerPanelRef}");
    expect(todoDetail).toContain("initialFocusRef={meetingPickerSearchRef}");
  });

  it("会议编辑弹窗与关联待办选择器接入共享焦点契约", () => {
    expect(meetingEditor).toContain('from "./modalFocus"');
    expect(meetingEditor).toContain("useModalFocus(panelRef, titleRef);");
    expect(meetingEditor).toContain("ref={panelRef}");
    expect(meetingEditor).toContain("tabIndex={-1}");
    expect(meetingEditor).toContain("<MeetingTodoPickerFocus");
    expect(meetingEditor).toContain("confirmDeleteRef");
    expect(meetingTodoPicker).toContain('from "./modalFocus"');
    const focus = sliceBetween(
      meetingTodoPicker,
      "export function MeetingTodoPickerFocus(",
      "export function MeetingTodoPicker(",
    );
    expect(focus).toContain("useModalFocus(panelRef, initialFocusRef);");
    expect(meetingTodoPicker).toContain("ref={panelRef}");
    expect(meetingTodoPicker).toContain("tabIndex={-1}");
  });

  it("进展文本 role=button 支持 Enter/Space 进入编辑", () => {
    const tipStart = todoDetail.indexOf('data-tip="点击修改进展"');
    expect(tipStart).toBeGreaterThan(-1);
    const buttonStart = todoDetail.lastIndexOf("<b", tipStart);
    const buttonEnd = todoDetail.indexOf("{entry.text}", tipStart);
    const button = todoDetail.slice(buttonStart, buttonEnd);
    expect(button).toContain('role="button"');
    expect(button).toContain("tabIndex={0}");
    expect(button).toContain("onKeyDown={(e) => {");
    expect(button).toContain('e.key === "Enter" || e.key === " "');
    expect(button).toContain("startProgressEdit(entry)");
  });
});
