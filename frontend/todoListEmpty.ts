import type { TodoSmartView } from "./TodoPage";

/** Empty-state copy for a non-empty list source whose current filters show no rows. */
export function listEmptyCopy({
  completedView,
  query,
  hasFilter,
  smartView,
  filterName,
}: {
  completedView: boolean;
  query: string;
  hasFilter: boolean;
  smartView: TodoSmartView;
  filterName?: string;
}): { text: string; detail: string } {
  const trimmed = query.trim();
  if (trimmed) {
    return {
      text: completedView ? "没有匹配的已完成待办" : "没有匹配的待办",
      detail: `没有内容包含「${trimmed}」`,
    };
  }
  const doneSuffix = completedView ? "已完成待办" : "待办";
  if (hasFilter) {
    return {
      text: completedView
        ? "当前筛选没有符合条件的已完成待办"
        : "当前筛选没有符合条件的待办",
      detail: filterName
        ? `「${filterName}」下没有${doneSuffix}；可切换到「不限筛选」，或编辑筛选条件。`
        : `当前筛选下没有${doneSuffix}；可切换到「不限筛选」，或编辑筛选条件。`,
    };
  }
  if (!completedView && smartView === "today") {
    return {
      text: "今天没有待办",
      detail:
        "把待办加入「我的今天」后会显示在这里，可切换到「全部」查看其他待办。",
    };
  }
  if (!completedView && smartView === "important") {
    return {
      text: "没有重要的待办",
      detail:
        "把待办的优先级设为「重要」后会显示在这里，可切换到「全部」查看其他待办。",
    };
  }
  if (!completedView && smartView === "planned") {
    return {
      text: "没有已安排日期的待办",
      detail:
        "给待办设置截止日期后会显示在这里，可切换到「全部」查看其他待办。",
    };
  }
  return {
    text: completedView ? "没有符合条件的已完成待办" : "没有符合条件的待办",
    detail: `当前视图下没有可显示的${doneSuffix}，可切换视图或清除筛选条件。`,
  };
}
