import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { consumeEscape, resolveDetailEscape } from "./escapeLayer";

function makeEvent(key, options = {}) {
  const event = {
    key,
    prevented: false,
    stopped: false,
    get defaultPrevented() {
      return Boolean(options.defaultPrevented) || event.prevented;
    },
    preventDefault() {
      event.prevented = true;
    },
    stopPropagation() {
      event.stopped = true;
    },
  };
  return event;
}

const read = (name) =>
  fs.readFileSync(new URL(`./${name}`, import.meta.url), "utf8");

describe("分层 Escape 消费", () => {
  it("最内层消费未处理的 Escape 并阻止事件继续冒泡", () => {
    const event = makeEvent("Escape");
    expect(consumeEscape(event)).toBe(true);
    expect(event.prevented).toBe(true);
    expect(event.stopped).toBe(true);
    expect(consumeEscape(event)).toBe(false);
  });

  it("不消费其他按键或已被内层处理的 Escape", () => {
    const enter = makeEvent("Enter");
    expect(consumeEscape(enter)).toBe(false);
    expect(enter.prevented).toBe(false);
    expect(enter.stopped).toBe(false);
    const handled = makeEvent("Escape", { defaultPrevented: true });
    expect(consumeEscape(handled)).toBe(false);
    expect(handled.prevented).toBe(false);
    expect(handled.stopped).toBe(false);
  });
});

describe("TodoDetail 的 Escape 分层", () => {
  const base = {
    defaultPrevented: false,
    meetingPickerOpen: false,
    editingChildId: null,
    editingProgressIndex: null,
    typing: false,
  };

  it("已被内层消费的 Escape 不再关闭详情", () => {
    expect(
      resolveDetailEscape({
        ...base,
        defaultPrevented: true,
        meetingPickerOpen: true,
        typing: true,
      }),
    ).toBe("ignore");
  });

  it("会议选择器优先于输入态，输入框聚焦仍可关闭选择器", () => {
    expect(
      resolveDetailEscape({
        ...base,
        meetingPickerOpen: true,
        typing: true,
      }),
    ).toBe("close-meeting-picker");
  });

  it("先取消内联子项/进展编辑，再忽略普通文本输入", () => {
    expect(
      resolveDetailEscape({
        ...base,
        editingChildId: "child-1",
        typing: true,
      }),
    ).toBe("cancel-child-edit");
    expect(
      resolveDetailEscape({
        ...base,
        editingProgressIndex: 0,
        typing: true,
      }),
    ).toBe("cancel-progress-edit");
    expect(resolveDetailEscape({ ...base, typing: true })).toBe("ignore");
  });

  it("无内层状态且非文本输入时才关闭详情", () => {
    expect(resolveDetailEscape(base)).toBe("close-detail");
  });
});

describe("弹层与详情页 Escape 接线", () => {
  const components = read("components.tsx");
  const dateField = read("DateField.tsx");
  const dateTimeFields = read("DateTimeFields.tsx");
  const detail = read("TodoDetail.tsx");
  const meetings = read("TodoMeetings.tsx");
  const page = read("TodoPage.tsx");

  it("下拉与日期弹层用共享 hook 消费 Escape 并归还焦点", () => {
    expect(components).toContain('from "./escapeLayer"');
    expect(components).toContain("useEscapeDismiss(open, () => {");
    expect(components).toContain("triggerRef.current?.focus();");
    expect(components).not.toContain(
      'if (event.key === "Escape") setOpen(false);',
    );

    expect(dateField).toContain('from "./escapeLayer"');
    expect(dateField).toContain("useEscapeDismiss(open, () => {");
    expect(dateField).toContain("trigRef.current?.focus();");
    expect(dateField).not.toContain('if (e.key === "Escape") setOpen(false);');

    expect(dateTimeFields).toContain('from "./escapeLayer"');
    expect(dateTimeFields).toContain("useEscapeDismiss(open !== null, () => {");
    expect(dateTimeFields).toContain("activeTrig()?.focus();");
    expect(dateTimeFields).not.toContain(
      'if (e.key === "Escape") setOpen(null);',
    );
  });

  it("详情页主动检查已消费事件与文本输入，内联编辑自行消费", () => {
    expect(detail).toContain("resolveDetailEscape({");
    expect(detail).toContain("defaultPrevented: e.defaultPrevented,");
    expect(detail).toContain("editingChildId,");
    expect(detail).toContain("editingProgressIndex,");
    expect(detail).toContain('el.tagName === "SELECT"');
    const childEdit = detail.slice(
      detail.indexOf('aria-label="编辑子项标题"'),
      detail.indexOf('aria-label="保存子项标题"'),
    );
    expect(childEdit).toContain('if (e.key === "Escape") {');
    expect(childEdit).toContain("e.preventDefault();");
    expect(childEdit).toContain("e.stopPropagation();");
    expect(childEdit).toContain("setEditingChildId(null);");
    const progressStart = detail.indexOf('aria-label="修改进展"');
    const progressEdit = detail.slice(
      progressStart,
      detail.indexOf('aria-label="保存进展修改"', progressStart),
    );
    expect(progressEdit).toContain('else if (e.key === "Escape") {');
    expect(progressEdit).toContain("e.preventDefault();");
    expect(progressEdit).toContain("e.stopPropagation();");
    expect(progressEdit).toContain("setEditingProgressIndex(null);");
  });

  it("会议编辑器与待办弹窗不再查询内层 DOM 类名", () => {
    expect(meetings).not.toContain(".dt-date-pop");
    expect(meetings).not.toContain(".fg-datepicker");
    expect(meetings).toContain("event.defaultPrevented");
    expect(page).not.toContain('document.querySelector(".app-sort-menu")');
    expect(page).not.toContain(
      'window.addEventListener("keydown", onKey, true)',
    );
    expect(page).toContain(
      'if (event.key !== "Escape" || event.defaultPrevented) return;',
    );
  });
});
