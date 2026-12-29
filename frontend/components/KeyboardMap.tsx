import { memo, useLayoutEffect, useRef } from "react";
import type { CSSProperties } from "react";
import { useLiveKeyCounts } from "../useLiveKeyCounts";
import { useKeyFeedback } from "../useKeyFeedback";
import { heatRgb, keyboardEntries, number } from "../lib";
import type { LiveCountSnapshot } from "../types";
import { HeatScale } from "./layout";
import {
  functionKeys,
  functionZoneKeys,
  keyboardRows,
  MOUSE_OUTLINE_PATH,
  mouseCompactLabels,
  mouseZones,
  numpadKeys,
} from "./keyboardLayout";
import type { KeyboardKeyDef } from "./keyboardLayout";

function KeyboardMapImpl({
  counts,
  liveCounts,
  liveStart = "",
  liveEnd = "",
  compact = false,
  mainOnly = false,
  hideFunctionRow = false,
  showMouseButtons = false,
  animateInput = true,
  formatCount = number,
}: {
  counts: Record<string, number>;
  liveCounts?: LiveCountSnapshot;
  liveStart?: string;
  liveEnd?: string;
  compact?: boolean;
  mainOnly?: boolean;
  hideFunctionRow?: boolean;
  showMouseButtons?: boolean;
  animateInput?: boolean;
  formatCount?: (count: number) => string;
}) {
  // 纯展示热力图：键位不支持点击选中，但也不渲染成禁用/只读的样子。
  const frameRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const legendRef = useRef<HTMLSpanElement>(null);
  useLiveKeyCounts(
    stageRef,
    legendRef,
    counts,
    liveCounts,
    liveStart,
    liveEnd,
    formatCount,
  );
  useKeyFeedback(stageRef, animateInput);
  const top = keyboardEntries(counts);
  const max = top[0]?.[1] ?? 0;
  const mouseMax = Math.max(
    ...mouseZones.map((zone) => counts[zone.key] ?? 0),
    1,
  );
  useLayoutEffect(() => {
    const frame = frameRef.current;
    const stage = stageRef.current;
    if (!frame || !stage) return;
    const designWidth = 826;
    const resize = () => {
      const available = frame.clientWidth;
      if (!available) return;
      const scale = available / designWidth;
      stage.style.setProperty("--keyboard-scale", String(scale));
      stage.style.width = designWidth + "px";
      stage.style.transform = "scale(" + scale + ")";
      frame.style.height = stage.offsetHeight * scale + "px";
    };
    const observer = new ResizeObserver(resize);
    observer.observe(frame);
    observer.observe(stage);
    resize();
    return () => observer.disconnect();
  }, [compact, mainOnly, hideFunctionRow, showMouseButtons]);
  const renderKey = (item: KeyboardKeyDef, gridded = false) => {
    const n = counts[item.key] ?? 0;
    return (
      <div
        key={item.key}
        data-input-key={item.key}
        data-input-label={item.label}
        className="key"
        style={
          {
            flex: gridded ? undefined : (item.size ?? 1),
            gridArea: item.area,
            "--heat": max ? Math.sqrt(n / max) : 0,
            "--heat-rgb": heatRgb(n, max),
          } as CSSProperties
        }
        data-tip={item.label + " · " + number(n) + " 次"}
        aria-label={item.label + " 键，" + number(n) + " 次"}
      >
        <span>{item.label}</span>
        {!compact && (
          <small data-live-count={item.key} data-zero-dash="true">
            {n ? formatCount(n) : "—"}
          </small>
        )}
      </div>
    );
  };
  return (
    <>
      <div className="keyboard-scroll">
        <div className="keyboard-frame" ref={frameRef}>
          <div
            className={"heatmap-system" + (compact ? " compact" : "")}
            ref={stageRef}
          >
            <div className="heatmap-zone heatmap-top-zone">
              <section className="keyboard-section keyboard-main-area">
                {!hideFunctionRow && (
                  <div className="keyboard-section-label keyboard-label-row">
                    <span>主键区 · Esc / F 区</span>
                    <HeatScale ref={legendRef} />
                  </div>
                )}
                {showMouseButtons && (
                  <div
                    className="keyboard-mouse-panel"
                    role="group"
                    aria-label="鼠标输入频次"
                  >
                    <div className="keyboard-mouse-row">
                      {mouseZones.map((zone) => {
                        const n = counts[zone.key] ?? 0;
                        return (
                          <div
                            className="keyboard-mouse-key"
                            key={zone.key}
                            data-input-key={zone.key}
                            data-input-label={zone.label}
                            style={
                              {
                                "--heat": Math.sqrt(n / mouseMax),
                                "--heat-rgb": heatRgb(n, mouseMax),
                              } as CSSProperties
                            }
                            data-tip={zone.label + " · " + number(n) + " 次"}
                          >
                            <span>
                              {mouseCompactLabels[zone.key] ?? zone.label}
                            </span>
                            <b data-live-count={zone.key}>{formatCount(n)}</b>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
                <div className="keyboard-map">
                  {!hideFunctionRow && (
                    <div className="key-row function-key-row">
                      {functionKeys.map((item) => renderKey(item))}
                    </div>
                  )}
                  {keyboardRows.map((row, i) => (
                    <div className="key-row" key={i}>
                      {row.map((item) => renderKey(item))}
                    </div>
                  ))}
                </div>
              </section>
            </div>
            {!mainOnly && (
              <div className="heatmap-zone heatmap-bottom-zone">
                <div className="control-stack">
                  <span className="keyboard-section-label function-zone-label">
                    功能区
                  </span>
                  <div className="function-zone-grid">
                    {functionZoneKeys.map((item) => renderKey(item, true))}
                  </div>
                </div>
                <section className="keyboard-cluster numpad-cluster numpad-panel">
                  <span className="keyboard-section-label">数字小键盘</span>
                  <div className="key-grid numpad-grid">
                    {numpadKeys.map((item) => renderKey(item, true))}
                  </div>
                </section>
                <section className="mouse-cluster mouse-panel">
                  <span className="keyboard-section-label">鼠标热区</span>
                  <svg
                    width="0"
                    height="0"
                    style={{ position: "absolute" }}
                    aria-hidden="true"
                  >
                    <defs>
                      <clipPath
                        id="mouse-outline-clip"
                        clipPathUnits="objectBoundingBox"
                      >
                        <path d={MOUSE_OUTLINE_PATH} />
                      </clipPath>
                    </defs>
                  </svg>
                  <div className="mouse-device-layout">
                    <div
                      className="mouse-device"
                      role="group"
                      aria-label="鼠标按键与滚动热区"
                    >
                      {mouseZones.map((zone) => {
                        const n = counts[zone.key] ?? 0;
                        return (
                          <div
                            key={zone.key}
                            data-input-key={zone.key}
                            data-input-label={zone.label}
                            className={"mouse-zone " + zone.className}
                            style={
                              {
                                "--heat": Math.sqrt(n / mouseMax),
                                "--heat-rgb": heatRgb(n, mouseMax),
                              } as CSSProperties
                            }
                            data-tip={zone.label + " · " + number(n) + " 次"}
                          >
                            <span>{zone.label}</span>
                            <b data-live-count={zone.key}>{formatCount(n)}</b>
                          </div>
                        );
                      })}
                      <span className="mouse-wheel" />
                    </div>
                  </div>
                </section>
              </div>
            )}
          </div>
        </div>
      </div>
    </>
  );
}
// ~100 keys recompute heat colors and sort on every render; skip that work
// while the underlying counts object is unchanged (parent re-renders on every
// status tick even when the report is identical).
export const KeyboardMap = memo(KeyboardMapImpl);
