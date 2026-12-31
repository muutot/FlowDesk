import { duration } from "../../lib";
import type { ForegroundDay } from "../../types";

/** Year heatmap: 7 rows (weekday) x one column per week, 5 shade levels.
 *  Rendered as ONE CSS grid with column flow so every day is a grid item —
 *  no per-week wrapper, which previously stretched/collapsed into vertical
 *  bars whenever a column had fewer than 7 cells. */
/** 图例（少/多 + 空格底色 + 4 档彩色）：渲染在卡片标题行的操作区，
 *  不随热力图网格排版。 */
export function FgHeatLegend() {
  const shades = [
    "var(--heat-l1)",
    "var(--heat-l2)",
    "var(--heat-l3)",
    "var(--heat-l4)",
  ];
  return (
    <div className="fg-heat-legend" aria-label="热力图色阶">
      <span>少</span>
      <i className="blank" />
      {shades.map((c, i) => (
        <i key={i} style={{ background: c }} />
      ))}
      <span>多</span>
    </div>
  );
}

/** 年热力图（Hindsight 式骨架，clean-room 重写）：
 *  - 每列一周、列优先单一 grid，格子 1:1 正方形，minmax(0, 22px) 自适应；
 *  - months 行与 grid 共用同一份列模板，标签写在"该列含 1 号"的那列；
 *  - 分隔线不占宽度：画在格子右侧 3px 缝隙正中的伪元素上，跨月画实线。
 */
export function YearHeatmap({ days }: { days: ForegroundDay[] }) {
  const byDate = new Map(
    days.map((d) => [d.date, d.categories.reduce((s, c) => s + c.seconds, 0)]),
  );
  const max = Math.max(1, ...byDate.values());
  const year = days[0]?.date.slice(0, 4) ?? String(new Date().getFullYear());
  const recordedDays = [...byDate.values()].filter((s) => s > 0).length;
  const yearTotal = [...byDate.values()].reduce((s, v) => s + v, 0);
  const start = new Date(`${year}-01-01T00:00:00`);
  const end = new Date(`${year}-12-31T00:00:00`);

  type Cell = { date: string; secs: number; level: number } | null;
  const cells: Cell[] = [];
  const lead = (start.getDay() + 6) % 7; // Monday = 0
  for (let i = 0; i < lead; i++) cells.push(null);
  for (let d = new Date(start); d <= end; d.setDate(d.getDate() + 1)) {
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const secs = byDate.get(key) ?? 0;
    const level = secs === 0 ? 0 : Math.min(4, Math.ceil((secs / max) * 4));
    cells.push({ date: key, secs, level });
  }
  while (cells.length % 7 !== 0) cells.push(null);
  const weeks: Cell[][] = [];
  for (let i = 0; i < cells.length; i += 7) weeks.push(cells.slice(i, i + 7));

  const MONTHS = [
    "1月",
    "2月",
    "3月",
    "4月",
    "5月",
    "6月",
    "7月",
    "8月",
    "9月",
    "10月",
    "11月",
    "12月",
  ];
  // 列头标签：该列里有"1 号"的那列写当月；首列不是 1 号开头时补首列月份。
  const monthCols: { month: number; col: number }[] = [];
  weeks.forEach((week, col) => {
    const hit = week.find((c) => c && c.date.endsWith("-01"));
    if (hit) monthCols.push({ month: Number(hit.date.slice(5, 7)) - 1, col });
  });
  const firstReal = weeks[0]?.find((c) => c);
  if (
    firstReal &&
    !firstReal.date.endsWith("-01") &&
    !monthCols.some((m) => m.col <= 2)
  ) {
    monthCols.unshift({
      month: Number(firstReal.date.slice(5, 7)) - 1,
      col: 0,
    });
  }
  // 右缝线：该格与右侧格子不同月。
  const monthLine = (col: number, row: number) =>
    weeks[col][row] &&
    weeks[col][row]!.date.slice(0, 7) !==
      weeks[col + 1]?.[row]?.date.slice(0, 7);
  // 下缝线：该格与下方格子不同月（同列内垂直边界，如 1/31 → 2/1）。
  const monthLineBelow = (col: number, row: number) =>
    !!weeks[col][row] &&
    !!weeks[col][row + 1] && // 最后一行下方无格：不画（否则整条底边冒出来）
    weeks[col][row]!.date.slice(0, 7) !== weeks[col][row + 1]!.date.slice(0, 7);

  const shades = [
    "",
    "var(--heat-l1)",
    "var(--heat-l2)",
    "var(--heat-l3)",
    "var(--heat-l4)",
  ];
  const cols = weeks.length;

  return (
    <div className="fg-heatmap">
      <div className="fg-heat-months" aria-hidden="true">
        {monthCols.map(({ month, col }) => (
          <span key={col} style={{ gridColumnStart: col + 1 }}>
            {MONTHS[month]}
          </span>
        ))}
      </div>
      <div className="fg-heat-weekdays" aria-hidden="true">
        <span>周一</span>
        <span>周四</span>
        <span>周日</span>
      </div>
      <div
        className="fg-heat-grid"
        style={{ ["--fg-heat-cols" as any]: cols }}
        role="group"
        aria-label={`${year} 年前台时长热力图，${recordedDays} 天有记录，合计 ${duration(yearTotal)}`}
      >
        {weeks.flatMap((week, col) =>
          week.map((item, row) => {
            if (!item)
              return (
                <span
                  key={`${col}-${row}`}
                  className="fg-heat-cell blank"
                  aria-hidden="true"
                  style={{
                    ...(monthLine(col, row)
                      ? ({ "--heat-month-edge": "1" } as React.CSSProperties)
                      : {}),
                    ...(monthLineBelow(col, row)
                      ? ({ "--heat-month-bottom": "1" } as React.CSSProperties)
                      : {}),
                  }}
                />
              );
            const label = `${item.date} · ${duration(item.secs)}`;
            return (
              <span
                key={`${col}-${row}`}
                className="fg-heat-cell"
                role="img"
                tabIndex={0}
                aria-label={label}
                style={{
                  ...(item.level > 0
                    ? { backgroundColor: shades[item.level] }
                    : {}),
                  ...(monthLine(col, row)
                    ? ({ "--heat-month-edge": "1" } as React.CSSProperties)
                    : {}),
                  // 月份边界也发生在同一列内垂直方向（1/31 → 2/1 相邻两行），
                  // 那条分割线画在该格下缝。
                  ...(monthLineBelow(col, row)
                    ? ({ "--heat-month-bottom": "1" } as React.CSSProperties)
                    : {}),
                }}
                data-tip={label}
              />
            );
          }),
        )}
      </div>
    </div>
  );
}
