import { describe, expect, it } from "vitest";
import {
  cacheDragRowRects,
  moveDragSession,
  startDragSession,
} from "./reorderGesture";

describe("cacheDragRowRects", () => {
  it("只测量一次 DOM 行，并用缓存矩形得到与实时查询一致的目标", () => {
    let measurements = 0;
    const rows = [
      { top: 0, bottom: 40 },
      { top: 40, bottom: 80 },
      { top: 80, bottom: 120 },
    ].map(
      (rect) =>
        ({
          getBoundingClientRect: () => {
            measurements++;
            return rect;
          },
        }) as unknown as HTMLElement,
    );
    const cached = cacheDragRowRects(rows);
    expect(cached).toEqual([
      { top: 0, bottom: 40 },
      { top: 40, bottom: 80 },
      { top: 80, bottom: 120 },
    ]);
    expect(measurements).toBe(3);
    measurements = 0;

    const session = startDragSession({
      draggedId: "a",
      pointerId: 3,
      startY: 20,
      order: ["a", "b", "c"],
    });
    for (const clientY of [20, 60, 100, 30]) {
      const before = measurements;
      const cachedMove = moveDragSession(session, {
        pointerId: 3,
        clientY,
        rows: cached,
      });
      // Cached moves never touch the DOM.
      expect(measurements).toBe(before);
      const liveMove = moveDragSession(session, {
        pointerId: 3,
        clientY,
        rows,
      });
      expect(cachedMove).toEqual(liveMove);
    }
    expect(measurements).toBeGreaterThan(0);
  });
});
