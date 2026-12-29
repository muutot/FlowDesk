import { describe, expect, it } from "vitest";
import styles from "./styles.css?raw";
import { appSource as app } from "./appSource.mjs";

describe("sidebar", () => {
  it("keeps brand, navigation and settings without the removed info cards", () => {
    expect(app).toContain('className="brand"');
    expect(app).toContain('aria-label="主导航"');
    expect(app).toContain('className={"settings-nav "');
    for (const removedClass of [
      "workspace",
      "workspace-icon",
      "nav-caption",
      "privacy-mini",
      "privacy-icon",
    ]) {
      expect(app).not.toContain('className="' + removedClass + '"');
      expect(styles).not.toMatch(new RegExp("\\." + removedClass + "\\b"));
    }
    for (const removedCopy of [
      "个人工作台",
      "本机 · 私密统计",
      "工作空间",
      "只记录频次",
      "不记录输入内容。所有洞察仅属于你。",
    ]) {
      expect(app).not.toContain(removedCopy);
    }
  });
});
