import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { appSource } from "./appSource.mjs";

const app = appSource;
const appearance = fs.readFileSync(
  new URL("./AppearanceSettings.tsx", import.meta.url),
  "utf8",
);

describe("默认统计时段设置", () => {
  it("启动时经 resolveDefaultRangePreset 决定默认时段，当前区间从默认时段初始化", () => {
    const init = app.match(
      /const \[defaultRange, setDefaultRange\] = useState<RangePreset>\(\(\) =>\s*resolveDefaultRangePreset\(readDefaultRangePreset\(localStorage\), panelMode\),?\s*\);/,
    );
    expect(init).not.toBeNull();
    const rangeInit = app.match(
      /const \[range, setRange\] = useState<\{[\s\S]*?\}>\(\(\) => \{\s*const preset: RangePreset = defaultRange;\s*return \{ \.\.\.presetRange\(preset, today\)!, preset \};\s*\}\);/,
    );
    expect(rangeInit).not.toBeNull();
    expect(app.indexOf(init[0])).toBeLessThan(app.indexOf(rangeInit[0]));
    // 不再在组件里写死各界面回退分支，回退规则集中在 lib.ts 并单独测试。
    expect(app).not.toMatch(/panelMode \? "day" : "7d"/);
  });

  it("切换默认时段先应用到当前区间，持久化失败也不阻断", () => {
    const apply = app.match(
      /const applyDefaultRange = \(preset: RangePreset\) => \{([\s\S]*?)\n  \};/,
    );
    expect(apply).not.toBeNull();
    const body = apply[1];
    const setIndex = body.indexOf("setDefaultRange(preset)");
    const selectIndex = body.indexOf("selectRange(preset)");
    const writeIndex = body.indexOf(
      "writeDefaultRangePreset(localStorage, preset)",
    );
    expect(setIndex).toBeGreaterThan(-1);
    expect(selectIndex).toBeGreaterThan(setIndex);
    expect(writeIndex).toBeGreaterThan(selectIndex);
    // localStorage 可能不可用或只读，写入放在 try/catch 内且位于应用之后。
    expect(body).toMatch(
      /try \{\s*writeDefaultRangePreset\(localStorage, preset\);\s*\} catch \{/,
    );
  });

  it("偏好设置外观页提供五个快捷预设的选择控件并关联说明", () => {
    const appearanceStart = app.indexOf('{settingsTab === "appearance" && (');
    const startupStart = app.indexOf('{settingsTab === "startup" && (');
    expect(appearanceStart).toBeGreaterThan(-1);
    expect(startupStart).toBeGreaterThan(appearanceStart);
    // 外观面板内容拆分到 AppearanceSettings.tsx，仍按原断言检查其完整内容。
    const chunk = appearance;
    expect(chunk).toContain("<b>默认统计时段</b>");
    expect(chunk).toContain('<p id="default-range-hint">');
    expect(chunk).toMatch(
      /className="theme-toggle"\s+role="group"\s+aria-label="默认统计时段"\s+aria-describedby="default-range-hint"/,
    );
    // 选项由 RANGE_PRESETS 生成，因此不包含自定义区间。
    const group = chunk.match(
      /\{RANGE_PRESETS\.map\(\(preset\) => \(([\s\S]*?)\)\)\}/,
    );
    expect(group).not.toBeNull();
    expect(group[1]).toContain("aria-pressed={defaultRange === preset}");
    expect(group[1]).toContain("onClick={() => applyDefaultRange(preset)}");
    expect(group[1]).toContain("{presetLabel(preset)}");
  });
});
