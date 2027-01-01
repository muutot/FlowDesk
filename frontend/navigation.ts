import {
  LayoutDashboard,
  CalendarDays,
  FileText,
  ChartNoAxesCombined,
  Keyboard,
  Layers,
  Activity,
  Network,
  Clock3,
  ListTodo,
} from "lucide-react";
import type { Page } from "./types";

export const navigation = [
  { id: "overview", label: "总览", en: "Overview", icon: LayoutDashboard },
  {
    id: "timeline",
    label: "一日时间线",
    en: "Day timeline",
    icon: CalendarDays,
  },
  {
    id: "reports",
    label: "周/月报",
    en: "Reports",
    icon: FileText,
  },
  {
    id: "analytics",
    label: "趋势分析",
    en: "Analytics",
    icon: ChartNoAxesCombined,
  },
  { id: "keyboard", label: "键鼠热力", en: "Input map", icon: Keyboard },
  { id: "apps", label: "应用洞察", en: "Applications", icon: Layers },
  { id: "foreground", label: "前台时长", en: "Screen time", icon: Activity },
  { id: "network", label: "网络流量", en: "Network traffic", icon: Network },
  { id: "sessions", label: "活动会话", en: "Sessions", icon: Clock3 },
  { id: "todos", label: "待办清单", en: "Todos", icon: ListTodo },
] as const;

export function navigationEntry(page: Page) {
  return navigation.find((n) => n.id === page);
}
