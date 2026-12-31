import {
  Archive,
  CalendarDays,
  LayoutDashboard,
  LayoutGrid,
  ListTodo,
  UsersRound,
} from "lucide-react";
import * as service from "./service";
import {
  formatStoreHealthWarning,
  type StoreHealthWarning,
} from "./storeHealth";
import type { TodoTab } from "./TodoPage";
import { Tabs, type TabEntry } from "./components/Tabs";

const TABS: { key: TodoTab; label: string; icon: typeof LayoutDashboard }[] = [
  { key: "workbench", label: "工作台", icon: LayoutDashboard },
  { key: "calendar", label: "日历", icon: CalendarDays },
  { key: "quadrants", label: "四象限", icon: LayoutGrid },
  { key: "list", label: "清单", icon: ListTodo },
  { key: "archive", label: "归档", icon: Archive },
  { key: "meetings", label: "会议", icon: UsersRound },
];

/**
 * Chrome above the active todo tab: the tab strip, the browser-preview notice
 * and the persistent store-health / dismissible error banners.
 */
export function TodoPageHeader({
  tabBaseId,
  tab,
  onSelectTab,
  openArchive,
  storeWarnings,
  error,
  onDismissError,
}: {
  /** Base id shared with the page's tabpanel so tabs and panel link up. */
  tabBaseId: string;
  tab: TodoTab;
  onSelectTab: (tab: TodoTab) => void;
  openArchive: () => void;
  storeWarnings: StoreHealthWarning[];
  error: string;
  onDismissError: () => void;
}) {
  const tabs: TabEntry<TodoTab>[] = TABS.map((entry) => ({
    key: entry.key,
    label: (
      <>
        <entry.icon size={14} />
        {entry.label}
      </>
    ),
  }));
  return (
    <>
      <Tabs
        idBase={tabBaseId}
        className="settings-tabs todo-tabs"
        ariaLabel="待办分组"
        items={tabs}
        value={tab}
        onChange={(key) => {
          if (key === "archive") openArchive();
          else onSelectTab(key);
        }}
      />

      {!service.desktop && (
        <div className="demo-banner">
          <ListTodo size={15} />
          <span>
            <b>演示预览</b> ·
            {service.todosDemo
              ? "演示数据只保存在内存中，可以新增、编辑和删除；刷新页面后恢复初始示例，不会写入本机数据。"
              : "待办与会议只保存在桌面端的本机文件里，浏览器预览不读写本机数据。"}
          </span>
        </div>
      )}

      {storeWarnings.map((warning) => (
        <div className="error-banner" role="alert" key={warning.key}>
          <span>{formatStoreHealthWarning(warning)}</span>
        </div>
      ))}

      {error && (
        <div className="error-banner" role="alert">
          <span>{error}</span>
          <button type="button" onClick={onDismissError}>
            知道了
          </button>
        </div>
      )}
    </>
  );
}
