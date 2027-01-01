import type { DailyReportLayout, ReportSection } from "./dailyReport";

/** Fixed export width required by the roadmap (1080px PNG). */
export const DAILY_REPORT_PNG_WIDTH = 1080;

const FONT_STACK =
  '"Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", "Segoe UI", sans-serif';
const BG = "#f1ede4";
const CARD = "#fffdf9";
const INK = "#1f2933";
const MUTED = "#667085";
const ACCENT = "#2563eb";
const BORDER = "#ded8cc";
const SOFT = "#eef2f7";

const PAGE_PAD = 56;
const CARD_PAD = 32;
const CARD_W = DAILY_REPORT_PNG_WIDTH - PAGE_PAD * 2;

export type ReportPngRect = {
  kind: "rect";
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
  radius: number;
};

export type ReportPngText = {
  kind: "text";
  x: number;
  y: number;
  text: string;
  size: number;
  weight: number;
  color: string;
};

export type ReportPngOp = ReportPngRect | ReportPngText;

export type ReportPngModel = {
  width: number;
  height: number;
  background: string;
  ops: ReportPngOp[];
};

function charWidth(ch: string, size: number): number {
  const code = ch.codePointAt(0) ?? 0;
  if (code > 0x2e7f) return size;
  if (ch === " ") return size * 0.32;
  if (/[A-Z]/.test(ch)) return size * 0.68;
  if (/[ilI.,:;'|!]/.test(ch)) return size * 0.3;
  return size * 0.58;
}

/** Deterministic character-level wrapping used for both layout and export. */
export function wrapReportText(
  text: string,
  size: number,
  maxWidth: number,
): string[] {
  const lines: string[] = [];
  for (const paragraph of text.split("\n")) {
    let line = "";
    let width = 0;
    for (const ch of paragraph) {
      const w = charWidth(ch, size);
      if (line !== "" && width + w > maxWidth) {
        lines.push(line);
        line = ch;
        width = w;
      } else {
        line += ch;
        width += w;
      }
    }
    lines.push(line);
  }
  return lines.length > 0 ? lines : [""];
}

function pushText(
  ops: ReportPngOp[],
  x: number,
  y: number,
  text: string,
  size: number,
  weight: number,
  color: string,
) {
  for (const op of wrapTextOps(x, y, text, size, weight, color, CARD_W)) {
    ops.push(op);
  }
}

function wrapTextOps(
  x: number,
  y: number,
  text: string,
  size: number,
  weight: number,
  color: string,
  maxWidth: number,
): ReportPngText[] {
  return wrapReportText(text, size, maxWidth).map((line, index) => ({
    kind: "text",
    x,
    y: y + index * Math.round(size * 1.45),
    text: line,
    size,
    weight,
    color,
  }));
}

type PreparedSection = {
  section: ReportSection;
  height: number;
  build: (y: number) => ReportPngOp[];
};

function prepareSection(
  section: ReportSection,
  innerX: number,
  contentW: number,
): PreparedSection {
  const ops: ReportPngOp[] = [];
  let cursor = 0;

  const headingX = innerX + 18;
  ops.push({
    kind: "rect",
    x: innerX,
    y: 28,
    w: 6,
    h: 24,
    color: ACCENT,
    radius: 3,
  });
  pushText(ops, headingX, 28, section.title, 26, 700, INK);
  cursor = 80;

  if (section.kind === "metrics") {
    const columnGap = 28;
    const cellW = (contentW - columnGap) / 2;
    let rowY = cursor;
    for (let i = 0; i < section.metrics.length; i += 2) {
      const pair = section.metrics.slice(i, i + 2);
      let rowHeight = 0;
      pair.forEach((metric, col) => {
        const x = innerX + col * (cellW + columnGap);
        const text = `${metric.label}：${metric.value}`;
        const lines = wrapReportText(text, 20, cellW);
        lines.forEach((line, lineIndex) => {
          ops.push({
            kind: "text",
            x,
            y: rowY + lineIndex * 29,
            text: line,
            size: 20,
            weight: 500,
            color: INK,
          });
        });
        rowHeight = Math.max(rowHeight, lines.length * 29);
      });
      rowY += rowHeight + 12;
    }
    cursor = rowY + 4;
  } else if (section.kind === "list") {
    let listY = cursor;
    if (section.items.length === 0 && section.emptyText) {
      const lines = wrapReportText(section.emptyText, 20, contentW);
      lines.forEach((line, index) => {
        ops.push({
          kind: "text",
          x: innerX,
          y: listY + index * 29,
          text: line,
          size: 20,
          weight: 400,
          color: MUTED,
        });
      });
      listY += lines.length * 29 + 6;
    } else {
      for (const item of section.items) {
        const lines = wrapReportText(item, 20, contentW - 18);
        lines.forEach((line, index) => {
          if (index === 0) {
            ops.push({
              kind: "text",
              x: innerX,
              y: listY,
              text: "•",
              size: 20,
              weight: 700,
              color: ACCENT,
            });
          }
          ops.push({
            kind: "text",
            x: innerX + 18,
            y: listY + index * 29,
            text: line,
            size: 20,
            weight: 400,
            color: INK,
          });
        });
        listY += lines.length * 29 + 4;
      }
    }
    cursor = listY + 4;
  } else {
    const columns = [200, 210, 247, 247];
    const headers = ["指标", "当日", "近 7 日均值", "上周同日"];
    let tableY = cursor;
    ops.push({
      kind: "rect",
      x: innerX,
      y: tableY,
      w: contentW,
      h: 42,
      color: SOFT,
      radius: 6,
    });
    let headerX = innerX + 10;
    headers.forEach((header, col) => {
      ops.push({
        kind: "text",
        x: headerX,
        y: tableY + 10,
        text: header,
        size: 16,
        weight: 700,
        color: MUTED,
      });
      headerX += columns[col];
    });
    tableY += 50;
    for (const row of section.rows) {
      const cells = [row.label, row.current, row.sevenDay, row.lastWeek];
      const wrapped = cells.map((cell, col) =>
        wrapReportText(cell, 18, columns[col] - 14),
      );
      const maxLines = Math.max(...wrapped.map((lines) => lines.length));
      const rowHeight = maxLines * 26 + 14;
      let cellX = innerX + 10;
      wrapped.forEach((lines, col) => {
        const color =
          (col === 2 && row.sevenDayInsufficient) ||
          (col === 3 && row.lastWeekInsufficient)
            ? MUTED
            : INK;
        lines.forEach((line, lineIndex) => {
          ops.push({
            kind: "text",
            x: cellX,
            y: tableY + lineIndex * 26,
            text: line,
            size: 18,
            weight: col === 0 ? 600 : 400,
            color,
          });
        });
        cellX += columns[col];
      });
      tableY += rowHeight;
      ops.push({
        kind: "rect",
        x: innerX,
        y: tableY - 1,
        w: contentW,
        h: 1,
        color: BORDER,
        radius: 0,
      });
    }
    cursor = tableY + 8;
  }

  if (section.note) {
    const lines = wrapReportText(section.note, 16, contentW);
    lines.forEach((line, index) => {
      ops.push({
        kind: "text",
        x: innerX,
        y: cursor + index * 24,
        text: line,
        size: 16,
        weight: 400,
        color: MUTED,
      });
    });
    cursor += lines.length * 24 + 6;
  }

  const height = cursor + CARD_PAD - 8;
  return {
    section,
    height,
    // Shift relative ops into absolute card coordinates when building.
    build: (y) => shiftOps(ops, y),
  };
}

// Helper kept separate so prepareSection stays readable: prepareSection's
// ops are relative to the card top; shiftOps is joined with absolute card ops.
function shiftOps(ops: ReportPngOp[], dy: number): ReportPngOp[] {
  return ops.map((op) => ({ ...op, y: op.y + dy }));
}

/** Pure deterministic 1080px-wide PNG layout model (no DOM required). */
export function buildReportPngModel(layout: DailyReportLayout): ReportPngModel {
  const ops: ReportPngOp[] = [];
  const innerX = PAGE_PAD + CARD_PAD;
  const contentW = CARD_W - CARD_PAD * 2;
  let y = 64;

  ops.push({
    kind: "text",
    x: PAGE_PAD,
    y,
    text: "FLOWDESK · DAILY REPORT",
    size: 16,
    weight: 700,
    color: ACCENT,
  });
  y += 34;
  wrapReportText(layout.title, 44, CARD_W).forEach((line, index) => {
    ops.push({
      kind: "text",
      x: PAGE_PAD,
      y: y + index * 58,
      text: line,
      size: 44,
      weight: 700,
      color: INK,
    });
  });
  y += 58;
  ops.push({
    kind: "text",
    x: PAGE_PAD,
    y,
    text: layout.subtitle,
    size: 18,
    weight: 400,
    color: MUTED,
  });
  y += 40;
  ops.push({
    kind: "rect",
    x: PAGE_PAD,
    y,
    w: CARD_W,
    h: 2,
    color: BORDER,
    radius: 0,
  });
  y += 28;

  if (layout.empty) {
    const emptyText = layout.emptyText ?? "数据不足。";
    const lines = wrapReportText(emptyText, 22, contentW);
    const cardH = 44 + lines.length * 33 + 36;
    ops.push({
      kind: "rect",
      x: PAGE_PAD,
      y,
      w: CARD_W,
      h: cardH,
      color: CARD,
      radius: 16,
    });
    lines.forEach((line, index) => {
      ops.push({
        kind: "text",
        x: innerX,
        y: y + 44 + index * 33,
        text: line,
        size: 22,
        weight: 500,
        color: MUTED,
      });
    });
    y += cardH + 28;
  } else {
    for (const section of layout.sections) {
      const prepared = prepareSection(section, innerX, contentW);
      const cardY = y;
      ops.push({
        kind: "rect",
        x: PAGE_PAD,
        y: cardY,
        w: CARD_W,
        h: prepared.height,
        color: CARD,
        radius: 16,
      });
      const shifted = prepared.build(cardY);
      ops.push(...shifted);
      y += prepared.height + 22;
    }
  }

  y += 6;
  ops.push({
    kind: "text",
    x: PAGE_PAD,
    y,
    text: "由 FlowDesk 本机生成 · 无 AI · 无网络请求 · 不含窗口标题或路径",
    size: 15,
    weight: 400,
    color: MUTED,
  });
  y += 46;

  return {
    width: DAILY_REPORT_PNG_WIDTH,
    height: Math.ceil(y),
    background: BG,
    ops,
  };
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  const radius = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.arcTo(x + w, y, x + w, y + h, radius);
  ctx.arcTo(x + w, y + h, x, y + h, radius);
  ctx.arcTo(x, y + h, x, y, radius);
  ctx.arcTo(x, y, x + w, y, radius);
  ctx.closePath();
  ctx.fill();
}

/** Draw a report model onto an already-sized 2D canvas context. */
export function drawReportPng(
  ctx: CanvasRenderingContext2D,
  model: ReportPngModel,
): void {
  ctx.save();
  ctx.fillStyle = model.background;
  ctx.fillRect(0, 0, model.width, model.height);
  ctx.textBaseline = "top";
  ctx.textAlign = "left";
  for (const op of model.ops) {
    if (op.kind === "rect") {
      ctx.fillStyle = op.color;
      if (op.radius > 0) {
        roundedRect(ctx, op.x, op.y, op.w, op.h, op.radius);
      } else {
        ctx.fillRect(op.x, op.y, op.w, op.h);
      }
    } else {
      ctx.fillStyle = op.color;
      ctx.font = `${op.weight} ${op.size}px ${FONT_STACK}`;
      ctx.fillText(op.text, op.x, op.y);
    }
  }
  ctx.restore();
}

/** Render the PNG bytes in a browser/WebView2 canvas. */
export async function renderReportPngBytes(
  layout: DailyReportLayout,
): Promise<Uint8Array> {
  const model = buildReportPngModel(layout);
  const canvas = document.createElement("canvas");
  canvas.width = model.width;
  canvas.height = model.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("当前环境无法创建画布，无法导出 PNG。");
  drawReportPng(ctx, model);
  const blob = await new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((result) => {
      if (result) resolve(result);
      else reject(new Error("生成 PNG 失败。"));
    }, "image/png");
  });
  return new Uint8Array(await blob.arrayBuffer());
}

/** Every drawn text string in a model, flattened for privacy checks. */
export function reportPngStrings(model: ReportPngModel): string[] {
  return model.ops
    .filter((op): op is ReportPngText => op.kind === "text")
    .map((op) => op.text);
}
