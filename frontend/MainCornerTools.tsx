import {
  Pause,
  Play,
  RefreshCw,
  PictureInPicture2,
  Minus,
  Maximize2,
  X,
} from "lucide-react";
import { pauseSummary } from "./pauseStatus";
import type { Status } from "./types";

export function MainCornerTools({
  status,
  busy,
  loading,
  demo,
  onOpenFloatingOverview,
  onRefresh,
  onTogglePause,
  onMinimize,
  onToggleMaximize,
  onHide,
}: {
  status: Status | null;
  busy: boolean;
  loading: boolean;
  demo: boolean;
  onOpenFloatingOverview: () => void;
  onRefresh: () => void;
  onTogglePause: () => void;
  onMinimize: () => void;
  onToggleMaximize: () => void;
  onHide: () => void;
}) {
  const pause = pauseSummary(status);
  return (
    <div className="main-corner-tools" data-window-drag-blank>
      <button
        className="secondary-button"
        data-tip="在新窗口中打开悬浮总览"
        aria-label="打开悬浮总览"
        onClick={onOpenFloatingOverview}
      >
        <PictureInPicture2 size={15} />
        <span>悬浮总览</span>
      </button>
      <button
        className="icon-button"
        data-tip="刷新统计"
        aria-label="刷新统计"
        onClick={onRefresh}
      >
        <RefreshCw size={17} className={loading ? "spinning" : ""} />
      </button>
      <button
        className="secondary-button"
        aria-label={pause.buttonLabel}
        data-tip={pause.canToggle ? undefined : pause.reasonText}
        disabled={
          !status ||
          busy ||
          status.capture_enabled === false ||
          !pause.canToggle
        }
        onClick={onTogglePause}
      >
        {pause.manual ? <Play size={15} /> : <Pause size={15} />}
        <span>{pause.buttonLabel}</span>
      </button>
      <span
        className={
          "live-status " +
          (!status || status.paused || status.capture_enabled === false
            ? "idle"
            : "")
        }
      >
        <i />
        {demo
          ? "演示模式"
          : !status
            ? "未连接"
            : status.capture_enabled === false
              ? "验证模式 · 不采集"
              : pause.statusLabel}
      </span>
      <div className="main-window-controls" role="group" aria-label="窗口控制">
        <button
          className="main-window-control"
          aria-label="最小化"
          data-tip="最小化"
          onClick={onMinimize}
        >
          <Minus size={13} />
        </button>
        <button
          className="main-window-control"
          aria-label="最大化或还原"
          data-tip="最大化或还原"
          onClick={onToggleMaximize}
        >
          <Maximize2 size={12} />
        </button>
        <button
          className="main-window-control close"
          aria-label="关闭到托盘"
          data-tip="关闭到托盘"
          onClick={onHide}
        >
          <X size={14} />
        </button>
      </div>
    </div>
  );
}
