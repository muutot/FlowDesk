import { describe, expect, it } from "vitest";
import {
  DRAG_THRESHOLD_PX,
  commitDragSession,
  dragRowIndexAt,
  moveDragSession,
  reorderKeyAction,
  startDragSession,
  type DragMoveOutcome,
} from "./reorderGesture";

const list = [
  { top: 0, bottom: 40 },
  { top: 40, bottom: 80 },
  { top: 80, bottom: 120 },
];

function previewOf(outcome: DragMoveOutcome) {
  if (outcome.status !== "preview")
    throw new Error(`expected preview, got ${outcome.status}`);
  return outcome;
}

function fakeRow(top: number, bottom: number): HTMLElement {
  return {
    getBoundingClientRect: () => ({ top, bottom }),
  } as unknown as HTMLElement;
}

describe("dragRowIndexAt", () => {
  it("命中行区间，共享边界先命中前一行", () => {
    const rows = [
      { top: 0, bottom: 20 },
      { top: 30, bottom: 50 },
      { top: 60, bottom: 80 },
    ];
    expect(dragRowIndexAt(0, rows)).toBe(0);
    expect(dragRowIndexAt(20, rows)).toBe(0);
    expect(dragRowIndexAt(30, rows)).toBe(1);
    expect(dragRowIndexAt(50, rows)).toBe(1);
    expect(dragRowIndexAt(60, rows)).toBe(2);
    expect(dragRowIndexAt(80, rows)).toBe(2);
  });

  it("间隙与列表外返回 -1", () => {
    const rows = [
      { top: 0, bottom: 20 },
      { top: 30, bottom: 50 },
    ];
    expect(dragRowIndexAt(25, rows)).toBe(-1);
    expect(dragRowIndexAt(-1, rows)).toBe(-1);
    expect(dragRowIndexAt(51, rows)).toBe(-1);
    expect(dragRowIndexAt(10, [])).toBe(-1);
  });

  it("接受带 getBoundingClientRect 的 DOM 行", () => {
    const rows = [fakeRow(0, 20), fakeRow(30, 50)];
    expect(dragRowIndexAt(5, rows)).toBe(0);
    expect(dragRowIndexAt(25, rows)).toBe(-1);
    expect(dragRowIndexAt(35, rows)).toBe(1);
  });
});

describe("拖拽会话阈值与释放语义", () => {
  it("按下只记录基线副本，小于 4px 的移动保持 pending，释放不提交", () => {
    const order = ["a", "b", "c"];
    const session = startDragSession({
      draggedId: "a",
      pointerId: 7,
      startY: 20,
      order,
    });
    order.push("d");
    expect(session).toEqual({
      draggedId: "a",
      pointerId: 7,
      startY: 20,
      active: false,
      baseOrder: ["a", "b", "c"],
      previewOrder: null,
      parentId: null,
    });
    expect(DRAG_THRESHOLD_PX).toBe(4);

    const tiny = moveDragSession(session, {
      pointerId: 7,
      clientY: 23,
      rows: list,
    });
    expect(tiny).toEqual({ status: "pending", session });
    expect(commitDragSession(tiny.status === "pending" ? tiny.session : null)).toEqual(
      { kind: "none" },
    );

    const atThreshold = previewOf(
      moveDragSession(session, { pointerId: 7, clientY: 24, rows: list }),
    );
    expect(atThreshold.targetIndex).toBe(0);
    expect(atThreshold.order).toEqual(["a", "b", "c"]);
    expect(atThreshold.orderChanged).toBe(false);
    expect(atThreshold.session.active).toBe(true);
    expect(commitDragSession(atThreshold.session)).toEqual({ kind: "none" });
  });

  it("指针不匹配或落在行外时忽略", () => {
    const session = startDragSession({
      draggedId: "a",
      pointerId: 1,
      startY: 10,
      order: ["a", "b"],
    });
    expect(
      moveDragSession(session, { pointerId: 2, clientY: 50, rows: list }),
    ).toEqual({ status: "ignore" });
    const spaced = [
      { top: 0, bottom: 20 },
      { top: 40, bottom: 60 },
    ];
    expect(
      moveDragSession(session, { pointerId: 1, clientY: 30, rows: spaced }),
    ).toEqual({ status: "ignore" });
    expect(
      moveDragSession({ ...session, draggedId: null }, {
        pointerId: 1,
        clientY: 50,
        rows: list,
      }),
    ).toEqual({ status: "ignore" });
  });

  it("预览目标、目标槽位与提交结果来自指针按下时的基线", () => {
    const session = startDragSession({
      draggedId: "a",
      pointerId: 1,
      startY: 20,
      order: ["a", "b", "c"],
    });
    const down = previewOf(
      moveDragSession(session, { pointerId: 1, clientY: 100, rows: list }),
    );
    expect(down.targetIndex).toBe(2);
    expect(down.targetId).toBe("a");
    expect(down.order).toEqual(["b", "c", "a"]);
    expect(down.orderChanged).toBe(true);
    expect(down.session.previewOrder).toEqual(["b", "c", "a"]);

    // 回到基线槽位时仍按基线重算，不因预览行移动而振荡。
    const back = previewOf(
      moveDragSession(down.session, {
        pointerId: 1,
        clientY: 20,
        rows: list,
      }),
    );
    expect(back.targetIndex).toBe(0);
    expect(back.order).toEqual(["a", "b", "c"]);
    expect(back.orderChanged).toBe(true);
    expect(commitDragSession(back.session)).toEqual({ kind: "none" });

    const middle = previewOf(
      moveDragSession(session, { pointerId: 1, clientY: 60, rows: list }),
    );
    expect(middle.targetIndex).toBe(1);
    expect(middle.targetId).toBe("a");
    expect(middle.order).toEqual(["b", "a", "c"]);
    const expected = {
      kind: "commit",
      draggedId: "a",
      order: ["b", "a", "c"],
      targetIndex: 1,
      parentId: null,
    };
    expect(commitDragSession(middle.session)).toEqual(expected);
    expect(commitDragSession(middle.session, { cancelled: false })).toEqual(
      expected,
    );
    expect(commitDragSession(middle.session, { cancelled: true })).toEqual({
      kind: "cancelled",
    });
  });

  it("pointercancel/blur 走释放提交，显式取消才中止", () => {
    const start = startDragSession({
      draggedId: "x",
      pointerId: 2,
      startY: 10,
      order: ["x", "y"],
      parentId: "p",
    });
    const moved = previewOf(
      moveDragSession(start, {
        pointerId: 2,
        clientY: 50,
        rows: [
          { top: 0, bottom: 20 },
          { top: 40, bottom: 60 },
        ],
      }),
    );
    expect(moved.order).toEqual(["y", "x"]);
    const committed = {
      kind: "commit",
      draggedId: "x",
      order: ["y", "x"],
      targetIndex: 1,
      parentId: "p",
    };
    // pointerup, pointercancel 与 window blur 都调用 finishDrag() 释放提交。
    expect(commitDragSession(moved.session)).toEqual(committed);
    expect(commitDragSession(moved.session, { cancelled: false })).toEqual(
      committed,
    );
    // 选择集合变化中止路径调用 finishDrag(true)。
    expect(commitDragSession(moved.session, { cancelled: true })).toEqual({
      kind: "cancelled",
    });
    expect(commitDragSession(null)).toEqual({ kind: "none" });
    expect(commitDragSession(start)).toEqual({ kind: "none" });
  });

  it("选择或顺序变化中止手势，提交前再次校验基线", () => {
    const session = startDragSession({
      draggedId: "a",
      pointerId: 1,
      startY: 20,
      order: ["a", "b", "c"],
    });
    expect(
      moveDragSession(session, {
        pointerId: 1,
        clientY: 21,
        rows: list,
        currentIds: ["b", "a", "c"],
      }),
    ).toEqual({ status: "abort" });
    expect(
      moveDragSession(session, {
        pointerId: 1,
        clientY: 60,
        rows: list,
        currentIds: ["a", "b"],
      }),
    ).toEqual({ status: "abort" });

    const preview = previewOf(
      moveDragSession(session, {
        pointerId: 1,
        clientY: 60,
        rows: list,
        currentIds: ["a", "b", "c"],
      }),
    );
    expect(
      moveDragSession(preview.session, {
        pointerId: 1,
        clientY: 60,
        rows: list,
        currentIds: ["a", "c", "b"],
      }),
    ).toEqual({ status: "abort" });
    expect(
      commitDragSession(preview.session, { currentIds: ["a", "c", "b"] }),
    ).toEqual({ kind: "invalid" });
    expect(
      commitDragSession(preview.session, { currentIds: ["a", "b", "c"] }),
    ).toEqual({
      kind: "commit",
      draggedId: "a",
      order: ["b", "a", "c"],
      targetIndex: 1,
      parentId: null,
    });
  });

  it("子项拖拽要求列表长度与基线一致，缺失被拖条目视为无效", () => {
    const session = startDragSession({
      draggedId: "a",
      pointerId: 1,
      startY: 20,
      order: ["a", "b", "c"],
      parentId: "p",
    });
    const preview = previewOf(
      moveDragSession(session, { pointerId: 1, clientY: 60, rows: list }),
    );
    expect(
      commitDragSession(
        { ...preview.session, previewOrder: ["b", "a"] },
        { requireSameLength: true },
      ),
    ).toEqual({ kind: "invalid" });
    expect(
      commitDragSession({ ...preview.session, previewOrder: ["b", "c", "x"] }),
    ).toEqual({ kind: "invalid" });
  });
});

describe("reorderKeyAction", () => {
  const base = {
    key: "ArrowDown",
    index: 1,
    total: 3,
    title: "任务",
    busy: false,
    dragging: false,
    canReorder: true,
  };

  it("非方向键忽略", () => {
    expect(reorderKeyAction({ ...base, key: "Enter" })).toEqual({
      status: "ignore",
    });
    expect(reorderKeyAction({ ...base, key: "ArrowLeft" })).toEqual({
      status: "ignore",
    });
  });

  it("拖拽中、忙碌、单项或不可排序时阻止", () => {
    for (const override of [
      { dragging: true },
      { busy: true },
      { total: 1 },
      { canReorder: false },
    ]) {
      expect(reorderKeyAction({ ...base, ...override })).toEqual({
        status: "blocked",
      });
      expect(
        reorderKeyAction({ ...base, ...override, key: "ArrowUp" }),
      ).toEqual({ status: "blocked" });
    }
  });

  it("ArrowUp/ArrowDown 计算目标索引并报告边界", () => {
    expect(reorderKeyAction(base)).toEqual({
      status: "move",
      targetIndex: 2,
    });
    expect(reorderKeyAction({ ...base, key: "ArrowUp" })).toEqual({
      status: "move",
      targetIndex: 0,
    });
    expect(
      reorderKeyAction({ ...base, index: 0, key: "ArrowDown" }),
    ).toEqual({ status: "move", targetIndex: 1 });
    expect(
      reorderKeyAction({ ...base, index: 2, key: "ArrowUp" }),
    ).toEqual({ status: "move", targetIndex: 1 });
    expect(
      reorderKeyAction({ ...base, index: 0, key: "ArrowUp" }),
    ).toEqual({
      status: "boundary",
      message: "「任务」已在最前",
    });
    expect(
      reorderKeyAction({ ...base, index: 2, key: "ArrowDown" }),
    ).toEqual({
      status: "boundary",
      message: "「任务」已在最后",
    });
  });
});
