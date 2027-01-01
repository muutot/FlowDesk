import { describe, expect, it } from "vitest";
import styles from "./styles.css?raw";
import { appSource as app } from "./appSource.mjs";

const cornerToolsRules = [
  ...styles.matchAll(/\.main-corner-tools\s*\{([^}]+)\}/g),
].map((match) => match[1]);

describe("main window controls", () => {
  it("uses existing layout whitespace instead of a dedicated drag handle", () => {
    expect(app).toContain('<WindowDragRegion className="app-shell">');
    for (const area of [
      "sidebar",
      "main-shell",
      "page-heading",
      "main-corner-tools",
    ]) {
      expect(app).toContain('className="' + area + '" data-window-drag-blank');
    }
    expect(app).not.toContain("WindowDragHandle");
    expect(styles).not.toContain(".main-drag-handle");
  });
  it("anchors capture status and window controls to the viewport", () => {
    expect(cornerToolsRules[0]).toMatch(/position:\s*fixed\s*;/);
    expect(cornerToolsRules[0]).toMatch(/top:\s*8px\s*;/);
    expect(cornerToolsRules[0]).toMatch(/right:\s*24px\s*;/);
    expect(cornerToolsRules[0]).toMatch(/z-index:\s*6\s*;/);
  });

  it("hosts capture tools in the fixed corner chrome instead of the page heading", () => {
    const cornerStart = app.indexOf('className="main-corner-tools"');
    const controlsStart = app.indexOf('className="main-window-controls"');
    expect(cornerStart).toBeGreaterThan(-1);
    expect(controlsStart).toBeGreaterThan(cornerStart);
    const cornerChunk = app.slice(cornerStart, controlsStart);
    for (const label of ["打开悬浮总览", "刷新统计"]) {
      expect(cornerChunk).toContain('aria-label="' + label + '"');
    }
    expect(cornerChunk).toContain("pause.buttonLabel");
    expect(cornerChunk).toContain("pause.statusLabel");
    expect(cornerChunk).toContain("onClick={onTogglePause}");
    expect(app).not.toContain("heading-actions");
    expect(app).not.toContain("导出数据");
    expect(styles).not.toContain(".heading-actions");
    expect(styles).toContain(".main-corner-tools .secondary-button,");
    expect(styles).not.toContain(".floating-launch-button");
  });

  it("keeps viewport positioning at narrow window widths", () => {
    expect(cornerToolsRules.length).toBeGreaterThan(1);
    expect(cornerToolsRules.slice(1).join("\n")).not.toMatch(
      /position:\s*(absolute|relative|static|sticky)\b/,
    );
    expect(cornerToolsRules.slice(1).join("\n")).toMatch(/right:\s*12px\s*;/);
  });
});
