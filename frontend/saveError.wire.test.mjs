import { describe, expect, it } from "vitest";
import fs from "node:fs";

const app = fs.readFileSync(new URL("./App.tsx", import.meta.url), "utf8");

describe("退出保存失败提示接线", () => {
  it("注册 save-error 监听后再取走挂起错误并 toast", () => {
    const listenerStart = app.indexOf('listen<string>("save-error"');
    expect(listenerStart).toBeGreaterThan(-1);
    const drain = app.indexOf(
      'invoke<string | null>("take_pending_save_error")',
      listenerStart,
    );
    expect(drain).toBeGreaterThan(listenerStart);
    const drainBlock = app.slice(drain, app.indexOf(".catch(() => {});", drain));
    expect(drainBlock).toContain(".then((pending) => {");
    expect(drainBlock).toContain("if (!disposed && pending)");
    expect(drainBlock).toContain('setToast("保存失败，未退出：" + pending)');
  });

  it("save-error 事件回调 toast 并清空挂起错误", () => {
    const listenerStart = app.indexOf('listen<string>("save-error"');
    const callbackStart = app.indexOf("(event) => {", listenerStart);
    const callbackEnd = app.indexOf("}),", callbackStart);
    expect(callbackStart).toBeGreaterThan(listenerStart);
    const callback = app.slice(callbackStart, callbackEnd);
    expect(callback).toContain('setToast("保存失败，未退出：" + event.payload)');
    expect(callback).toContain('invoke("take_pending_save_error")');
    expect(callback.indexOf('invoke("take_pending_save_error")')).toBeGreaterThan(
      callback.indexOf('setToast("保存失败，未退出：" + event.payload)'),
    );
  });

  it("保留 status.save_error 横幅兜底", () => {
    expect(app).toContain("status?.save_error");
    expect(app).toContain("数据保存失败：{status.save_error}");
  });
});
