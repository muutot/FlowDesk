import { duration, number } from "../lib";
import type { SessionBucket } from "../lib";

export function SessionDuration({ buckets }: { buckets: SessionBucket[] }) {
  const max = Math.max(...buckets.map((bucket) => bucket.count), 1);
  return (
    <div className="session-duration-list">
      {buckets.map((bucket) => (
        <div className="session-duration-row" key={bucket.label}>
          <div>
            <span>{bucket.label}</span>
            <b>{bucket.count} 段</b>
          </div>
          <div className="session-duration-track">
            <i style={{ width: (bucket.count / max) * 100 + "%" }} />
          </div>
          <small>
            {bucket.share.toFixed(0)}% · {duration(bucket.active_seconds)} 活跃
          </small>
        </div>
      ))}
    </div>
  );
}

export function SessionHours({
  bins,
}: {
  bins: { hour: number; label: string; count: number; inputs: number }[];
}) {
  const max = Math.max(...bins.map((bin) => bin.count), 1);
  return (
    <div className="session-hours">
      <div
        className="session-hours-bars"
        role="img"
        aria-label="按开始小时统计的会话分布"
      >
        {bins.map((bin) => (
          <div
            className={"session-hour " + (bin.count ? "has-data" : "")}
            key={bin.hour}
            data-tip={`${bin.label}:00 · ${bin.count} 段 · ${number(bin.inputs)} 次输入`}
          >
            <i
              style={{
                height:
                  Math.max((bin.count / max) * 100, bin.count ? 8 : 2) + "%",
              }}
            />
          </div>
        ))}
      </div>
      <div className="session-hour-axis">
        {bins
          .filter((bin) => bin.hour % 4 === 0)
          .map((bin) => (
            <span key={bin.hour}>{bin.label}</span>
          ))}
      </div>
    </div>
  );
}
