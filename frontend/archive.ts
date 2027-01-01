import type {
  ArchiveDateRange,
  ArchiveRestoreResult,
  RestorePointInfo,
} from "./types";

const MODULE_LABELS: Record<string, string> = {
  stats: "键鼠统计",
  foreground_hourly: "前台小时时长",
  foreground_segments: "前台区段",
  foreground_categories: "应用分类",
  todos: "待办清单",
  meetings: "会议",
  reminders: "提醒设置",
  tray_settings: "托盘设置",
  panel_placement: "悬浮窗位置",
  privacy_settings: "采集排除",
  network_settings: "网络接口选择",
  preferences: "基础偏好",
  task_sessions: "任务会话",
  quick_capture: "快速捕获",
  break_reminders: "休息提醒",
  period_reports: "周/月报快照",
};

const MODULE_STATUS_LABELS: Record<string, string> = {
  ok: "可恢复",
  newer: "版本过新",
  missing: "缺失",
  unknown: "未知模块",
};

const RESTORE_REASON_LABELS: Record<string, string> = {
  "before-restore": "恢复完整归档前",
  "stats-import": "覆盖导入键鼠统计前",
  "traffic-import": "导入网络流量前",
  "sync-target-switch": "切换同步目标前",
  "todo-clear-done": "清空已完成待办前",
  "todo-clear-archived": "清空归档待办前",
  "todo-import": "导入待办前",
  "todo-restore-snapshot": "恢复待办快照前",
  "todo-import-snapshot": "待办旧快照",
};

export function archiveModuleLabel(name: string): string {
  return MODULE_LABELS[name] ?? (name || "未知模块");
}

export function archiveModuleStatusLabel(status: string): string {
  return MODULE_STATUS_LABELS[status] ?? (status || "未知状态");
}

export function archiveReasonLabel(reason: string): string {
  return RESTORE_REASON_LABELS[reason] ?? (reason || "自动恢复点");
}

export function formatArchiveDateRange(
  range: ArchiveDateRange | null | undefined,
): string {
  if (!range || !range.start || !range.end) return "无日期范围";
  if (range.start === range.end) return range.start;
  return `${range.start} — ${range.end}`;
}

export function formatRestorePointTime(
  point: Pick<RestorePointInfo, "createdAt" | "createdAtMs">,
): string {
  if (Number.isFinite(point.createdAtMs) && point.createdAtMs > 0) {
    const date = new Date(point.createdAtMs);
    if (!Number.isNaN(date.getTime())) {
      return date.toLocaleString("zh-CN", { hour12: false });
    }
  }
  return point.createdAt || "未知时间";
}

export function archiveRestoreSummary(
  result: Pick<ArchiveRestoreResult, "modules" | "failedCount">,
): string {
  const restored = result.modules.filter(
    (module) => module.status === "restored",
  ).length;
  const failed = Math.max(
    result.failedCount,
    result.modules.filter((module) => module.status === "failed").length,
  );
  if (restored === 0 && failed === 0) return "未恢复任何模块";
  if (failed > 0) return `已恢复 ${restored} 个模块，${failed} 个失败`;
  return `已恢复 ${restored} 个模块`;
}
