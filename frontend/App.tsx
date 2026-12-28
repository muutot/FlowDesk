import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, ReactNode } from "react";
import {
  LayoutDashboard,
  ChartNoAxesCombined,
  Keyboard,
  Mouse,
  Layers,
  Clock3,
  Settings2,
  ShieldCheck,
  ArrowUpRight,
  Download,
  Pause,
  Play,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CalendarDays,
  RefreshCw,
  ArrowRight,
  HardDrive,
  Upload,
  Info,
  X,
  Power,
  Check,
  Search,
  Activity,
  BarChart3,
  PieChart,
  Sun,
  Moon,
  PictureInPicture2,
  Minus,
  Maximize2,
  ListTodo,
  Network,
} from "lucide-react";
import { version } from "../package.json";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { installTip } from "./tip";
import { DateField } from "./DateField";
import type { ForegroundReport, Page, Report, Status, TodoItem } from "./types";
import { fgColor, fgLabel } from "./fgTheme";

import {
  HourStackChart,
  DayStackChart,
  CategoryDonut,
  ForegroundRanking,
  ForegroundCategories,
  FgHeatLegend,
  YearHeatmap,
} from "./components";
import {
  appName,
  dateKey,
  isValidDateKey,
  duration,
  number,
  appInsights,
  topShare,
  sessionBuckets,
  sessionHours,
  presetLabel,
  presetRange,
  RANGE_PRESETS,
  readDefaultRangePreset,
  writeDefaultRangePreset,
  resolveDefaultRangePreset,
  type RangePreset,
  FG_PRESETS,
  fgPresetLabel,
  fgPresetRange,
  fgRangeLabel,
  followTodayAnchor,
  shiftFgAnchor,
  type FgPreset,
} from "./lib";
import * as service from "./service";
import {
  blurOptics,
  frostedOptics,
  readBlurStrength,
  readFrostedStrength,
} from "./appearance";
import FloatingOverview from "./FloatingOverview";
import CategorySettings from "./CategorySettings";
import TodoPage from "./TodoPage";
import NetworkPage, { NetworkOverviewCard } from "./NetworkPage";
import { useNetworkReport } from "./useNetworkReport";
import { AppIcon } from "./AppIcon";
import { keyCapCount } from "./compactCount";
import WindowDragRegion from "./WindowDragRegion";
import { useDashboardData } from "./useDashboardData";
import {
  Panel,
  Metrics,
  TrendChart,
  KeyboardMap,
  KeyRanking,
  AppList,
  Empty,
  Note,
  ViewLink,
  HeatScale,
  AppComposition,
  DropdownSelect,
  AppIntensity,
  SessionDuration,
  SessionHours,
} from "./components";
type SortKey = "total" | "keys" | "clicks" | "active" | "intensity";
const sortOptions: { value: SortKey; label: string }[] = [
  { value: "total", label: "总输入" },
  { value: "keys", label: "键盘输入" },
  { value: "clicks", label: "鼠标点击" },
  { value: "active", label: "活跃时长" },
  { value: "intensity", label: "输入强度" },
];
const limitOptions = [5, 10, 20, 50, 0] as const;
type LimitValue = (typeof limitOptions)[number];
const limitLabel = (value: LimitValue) => (value ? `前 ${value} 个` : "全部");
const settingsTabs = [
  { key: "appearance", label: "外观" },
  { key: "startup", label: "启动" },
  { key: "storage", label: "采集存储" },
  { key: "backup", label: "数据备份" },
  { key: "categories", label: "应用分类" },
  { key: "privacy", label: "隐私" },
] as const;
type SettingsTab = (typeof settingsTabs)[number]["key"];
const navigation = [
  { id: "overview", label: "总览", en: "Overview", icon: LayoutDashboard },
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
function Dialog({
  title,
  children,
  onClose,
}: {
  title: string;
  children: ReactNode;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    d?.showModal();
    return () => d?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      className="dialog"
      onCancel={(e) => {
        // Prevent the browser from closing the <dialog> behind React's back:
        // otherwise `modal` state stays set and the same dialog can't be
        // reopened later (setModal with an unchanged value is a no-op).
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      aria-label={title}
    >
      <div className="dialog-heading">
        <h2>{title}</h2>
        <button
          aria-label="关闭对话框"
          className="icon-button"
          onClick={onClose}
        >
          <X size={18} />
        </button>
      </div>
      {children}
    </dialog>
  );
}
function stored(key: string): string | null {
  return (
    localStorage.getItem("flowdesk-" + key) ??
    localStorage.getItem("keymouse-" + key)
  );
}

const EMPTY_ASSIGNMENTS: { app: string; category: string }[] = [];

export default function App() {
  const panelMode =
    window.location.hash === "#panel" ||
    new URLSearchParams(window.location.search).get("panel") === "1";
  const [today, setToday] = useState(() => dateKey(new Date()));
  // Roll the date over at local midnight even while the window is idle, so a
  // long-running session doesn't keep querying/saving under yesterday's date.
  useEffect(() => {
    let timer = 0;
    const schedule = () => {
      const now = new Date();
      const next = new Date(now);
      next.setHours(24, 0, 0, 0);
      timer = window.setTimeout(
        () => {
          setToday(dateKey(new Date()));
          schedule();
        },
        next.getTime() - now.getTime() + 1000,
      );
    };
    schedule();
    return () => window.clearTimeout(timer);
  }, []);
  useEffect(() => {
    installTip();
  }, []);
  const [demo, setDemo] = useState(service.initialDemo);
  // Keep ?demo=1 in step with the demo state: feature-level demo gates (todo
  // and meeting fixtures) re-read the URL on every service call, so toggling
  // from the top-bar button must land in the URL too, not just in this state.
  const syncDemoUrl = (value: boolean) => {
    const url = new URL(window.location.href);
    if (value) url.searchParams.set("demo", "1");
    else url.searchParams.delete("demo");
    window.history.replaceState(null, "", url.toString());
    service.syncTodosDemoMode();
  };
  const applyDemo = (value: boolean) => {
    syncDemoUrl(value);
    setDemo(value);
  };
  useEffect(() => {
    const url = new URL(window.location.href);
    const has = url.searchParams.get("demo") === "1";
    if (demo === has) return;
    syncDemoUrl(demo);
  }, [demo]);
  const [page, setPage] = useState<Page>("overview");
  const [defaultRange, setDefaultRange] = useState<RangePreset>(() =>
    resolveDefaultRangePreset(readDefaultRangePreset(localStorage), panelMode),
  );
  const [range, setRange] = useState<{
    start: string;
    end: string;
    preset: RangePreset;
  }>(() => {
    const preset: RangePreset = defaultRange;
    return { ...presetRange(preset, today)!, preset };
  });
  const [toast, setToast] = useState("");
  const [busy, setBusy] = useState(false);
  const [modal, setModal] = useState<
    | "date"
    | "export"
    | "todos-export"
    | "todos-import"
    | "todos-restore"
    | "import"
    | "quit"
    | null
  >(null);
  const [custom, setCustom] = useState({ start: range.start, end: range.end });
  const [todoExportRange, setTodoExportRange] = useState({
    start: range.start,
    end: range.end,
  });
  const [todoImportDraft, setTodoImportDraft] = useState<{
    text: string;
    preview: service.TodoImportPreview;
  } | null>(null);
  const [importText, setImportText] = useState("");
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<SortKey>("total");
  const [limit, setLimit] = useState<LimitValue>(5);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("appearance");
  const [theme, setTheme] = useState(() => stored("theme-v3") ?? "dark");
  const [glass, setGlass] = useState(() => {
    const raw = stored("glass");
    if (raw === null) return 70;
    const saved = Number(raw);
    return Number.isFinite(saved) ? Math.min(90, Math.max(0, saved)) : 70;
  });
  const [still, setStill] = useState(() => stored("still") === "true");
  const [keyAnimation, setKeyAnimation] = useState(
    () => stored("key-animation") !== "false",
  );
  const [autostart, setAutostart] = useState(false);
  const [autostartReady, setAutostartReady] = useState(false);
  const [reminders, setReminders] = useState<service.ReminderSettings>({
    enabled: false,
    lead_minutes: 15,
  });
  const savedRemindersRef = useRef<service.ReminderSettings>({
    enabled: false,
    lead_minutes: 15,
  });
  const [remindersReady, setRemindersReady] = useState(false);
  const [panelRemember, setPanelRemember] = useState(true);
  const [panelHasSaved, setPanelHasSaved] = useState(false);
  const [panelReady, setPanelReady] = useState(false);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getAutostart()
      .then((enabled) => {
        if (!cancelled) {
          setAutostart(enabled);
          setAutostartReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setAutostartReady(true);
      });
    service
      .getReminderSettings()
      .then((settings) => {
        if (!cancelled) {
          savedRemindersRef.current = settings;
          setReminders(settings);
          setRemindersReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setRemindersReady(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getPanelPlacement()
      .then((p) => {
        if (!cancelled) {
          setPanelRemember(p.remember);
          setPanelHasSaved(p.hasSaved);
          setPanelReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setPanelReady(true);
      });
  }, []);
  useEffect(() => {
    localStorage.setItem("flowdesk-key-animation", String(keyAnimation));
  }, [keyAnimation]);
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key === "flowdesk-key-animation")
        setKeyAnimation(event.newValue !== "false");
      if (event.key === "flowdesk-still") setStill(event.newValue === "true");
      // Appearance preferences: another window (main ↔ floating panel)
      // wrote a new value. Re-parse through the same readers used on mount
      // so migration and clamping stay consistent. `event.newValue === null`
      // means the other window cleared the key; fall back to defaults.
      if (event.key === "flowdesk-theme-v3") setTheme(event.newValue ?? "dark");
      if (event.key === "flowdesk-glass") {
        const saved = event.newValue === null ? null : Number(event.newValue);
        setGlass(
          saved !== null && Number.isFinite(saved)
            ? Math.min(90, Math.max(0, saved))
            : 70,
        );
      }
      if (event.key === "flowdesk-blur-strength")
        setBlur(
          readBlurStrength(
            event.newValue === null
              ? localStorage
              : { getItem: () => event.newValue },
          ),
        );
      if (event.key === "flowdesk-frosted-strength")
        setFrosted(
          readFrostedStrength(
            event.newValue === null
              ? localStorage
              : { getItem: () => event.newValue },
          ),
        );
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);
  const [blur, setBlur] = useState(() => readBlurStrength(localStorage));
  const [frosted, setFrosted] = useState(() =>
    readFrostedStrength(localStorage),
  );
  useEffect(() => {
    if (!service.desktop || panelMode) return;
    void (async () => {
      try {
        if (!(await invoke<boolean>("is_smoke_test"))) return;
        const status = await service.getStatus(false);
        const resumed = await service.pause(false, false);
        const paused = await service.pause(true, false);
        const report = await service.getReport(today, today, false);
        await invoke("flush_data");
        const backup = await invoke<string>("export_data");
        const archive = JSON.parse(backup);
        await invoke("import_data", { text: backup });
        const after = await service.getReport(today, today, false);
        const interactions = await invoke<{ ok: boolean }>(
          "smoke_desktop_actions",
        );
        // Network traffic round trip: daily report, adapter selection and the
        // live event subscription all go through the real IPC surface.
        const network = await service.getNetworkReport(today, today, false);
        const networkSelection = await service.setNetworkSelection(
          "auto",
          null,
        );
        await service.setNetworkLive(true);
        await service.setNetworkLive(false);
        const networkAfter = await service.getNetworkReport(
          today,
          today,
          false,
        );
        // To-do round trip: the store is the only feature that writes its own
        // JSON file, so the smoke run proves create -> list -> toggle -> rename
        // -> delete -> clear against the real IPC surface, not just a unit
        // test of the store.
        const createdFirst = await service.createTodo({ title: "  写周报  " });
        const createdSecond = await service.createTodo({
          title: "写完的",
          due_date: "2026-12-10",
          priority: 3,
          tags: ["工作"],
        });
        const patched = await service.updateTodo(createdFirst.id, {
          notes: "备注内容",
          due_date: "2026-12-11",
        });
        const withProgress = await service.addTodoProgress(
          createdFirst.id,
          "写完一半",
        );
        const childDone = await service.setTodoDone(createdSecond.id, true);
        const cascadedParent = await service.createTodo({
          title: "父项",
          due_date: "2026-12-12",
        });
        const childA = await service.createTodo({
          title: "子项 A",
          parent_id: cascadedParent.id,
        });
        const childB = await service.createTodo({
          title: "子项 B",
          parent_id: cascadedParent.id,
        });
        // A third level proves nested subtasks round-trip over real IPC too.
        const grandchild = await service.createTodo({
          title: "孙项",
          parent_id: childA.id,
        });
        // One child done is not enough: the parent must stay open until the
        // last one closes, then close itself; finishing child A also closes
        // its grandchild on the way down.
        const partial = await service.setTodoDone(childB.id, true);
        const parentOnPartial = (await service.listTodos()).find(
          (item) => item.id === cascadedParent.id,
        );
        const finalStep = await service.setTodoDone(childA.id, true);
        // Completing is not archiving: finished rows wait in the completed
        // list until the explicit archive action moves them.
        const parentAfterCascade = (await service.listCompletedTodos()).find(
          (item) => item.id === cascadedParent.id,
        );
        const grandchildAfterCascade = (
          await service.listCompletedTodos()
        ).find((item) => item.id === grandchild.id);
        // Summary and family-closure lookups back the completed/archive views,
        // progress counters and meeting links without loading every row.
        const summaryAfterCascade = await service.getTodoSummary();
        const archivedByAction = await service.archiveCompletedTodos();
        const archivedAfterAction = await service.listArchivedTodos();
        const completedAfterAction = await service.listCompletedTodos();
        const resolvedAfterCascade = await service.getTodoSubtrees([
          grandchild.id,
        ]);
        // A parent with manual completion stays open after its last child
        // finishes and only closes when clicked itself; the switch also
        // round-trips through create_todo and update_todo.
        const manualParent = await service.createTodo({
          title: "手动父项",
          manual_complete: true,
        });
        const manualChild = await service.createTodo({
          title: "手动子项",
          parent_id: manualParent.id,
        });
        const manualChildDone = await service.setTodoDone(manualChild.id, true);
        const manualParentAfterChild = (await service.listTodos()).find(
          (item) => item.id === manualParent.id,
        );
        const manualParentDone = await service.setTodoDone(
          manualParent.id,
          true,
        );
        const manualParentAfterClick = (
          await service.listCompletedTodos()
        ).find((item) => item.id === manualParent.id);
        const removedManual = await service.deleteTodo(manualParent.id);
        const switchItem = await service.createTodo({ title: "开关待办" });
        const switchUpdated = await service.updateTodo(switchItem.id, {
          manual_complete: true,
        });
        const removedSwitch = await service.deleteTodo(switchItem.id);
        const removedWithParent = await service.deleteTodo(cascadedParent.id);
        const afterDelete = await service.listTodos();
        const archivedAfterDelete = await service.listArchivedTodos();
        const completedAfterDelete = await service.listCompletedTodos();
        const clearCandidate = await service.createTodo({
          title: "清空已完成候选",
        });
        await service.setTodoDone(clearCandidate.id, true);
        const cleared = await service.clearDoneTodos();
        const afterClear = await service.listTodos();
        const completedAfterClear = await service.listCompletedTodos();
        const archivedAfterClear = await service.listArchivedTodos();
        // Archive management round-trips unarchive, re-archive and clear.
        const unarchived = await service.setTodoArchived(
          createdSecond.id,
          false,
        );
        const archivedAfterUnarchive = await service.listArchivedTodos();
        const completedAfterUnarchive = await service.listCompletedTodos();
        const archivedAgain = await service.archiveCompletedTodos();
        const clearedArchived = await service.clearArchivedTodos();
        const archivedAfterClearArchived = await service.listArchivedTodos();
        // Child order, reparent, import snapshot and archive snapshot all
        // round-trip through the real IPC surface too.
        const reorderParent = await service.createTodo({
          title: "重排父项",
          due_date: "2026-12-13",
        });
        const reorderA = await service.createTodo({
          title: "重排 A",
          parent_id: reorderParent.id,
        });
        const reorderB = await service.createTodo({
          title: "重排 B",
          parent_id: reorderParent.id,
        });
        const reorderC = await service.createTodo({
          title: "重排 C",
          parent_id: reorderParent.id,
        });
        const reorderExpected = [reorderC.id, reorderA.id, reorderB.id];
        const reordered = await invoke<TodoItem[]>("reorder_todo_children", {
          parentId: reorderParent.id,
          orderedIds: reorderExpected,
        });
        const reorderedIds = (await service.listTodos())
          .filter((item) => item.parent_id === reorderParent.id)
          .map((item) => item.id);
        const reorderOk =
          reordered.length === 3 &&
          reordered.every(
            (item, index) =>
              item.id === reorderExpected[index] && item.sort_order === index,
          ) &&
          reorderedIds.join(",") === reorderExpected.join(",");
        const reorderGrandchild = await service.createTodo({
          title: "重排孙项",
          parent_id: reorderA.id,
        });
        const reparentTarget = await service.createTodo({
          title: "重挂目标",
        });
        const reparented = await invoke<TodoItem>("update_todo", {
          id: reorderA.id,
          patch: { parent_id: reparentTarget.id },
        });
        const reparentedSubtrees = await service.getTodoSubtrees([
          reorderGrandchild.id,
        ]);
        const reparentedParent = reparentedSubtrees.find(
          (item) => item.id === reparentTarget.id,
        );
        const reparentedA = reparentedSubtrees.find(
          (item) => item.id === reorderA.id,
        );
        const reparentedGrandchild = reparentedSubtrees.find(
          (item) => item.id === reorderGrandchild.id,
        );
        const reparentDepth =
          reparentedGrandchild?.parent_id === reorderA.id &&
          reparentedA?.parent_id === reparentTarget.id &&
          reparentedParent?.parent_id === null
            ? 3
            : 0;
        const reparentOk =
          reparented.parent_id === reparentTarget.id &&
          reparentDepth === 3 &&
          !reparentedSubtrees.some((item) => item.id === reorderParent.id);
        const beforeImport = await service.listAllTodos();
        const exportedTodos = await invoke<string>("export_todos");
        const importPreview = await invoke<service.TodoImportPreview>(
          "preview_todo_import",
          { text: exportedTodos },
        );
        const importedTodoCount = await invoke<number>("import_todos", {
          text: exportedTodos,
        });
        const restoredImportCount = await invoke<number>(
          "restore_todos_snapshot",
        );
        const afterImportRestore = await service.listAllTodos();
        const beforeImportIds = beforeImport
          .map((item) => item.id)
          .sort()
          .join(",");
        const afterImportRestoreIds = afterImportRestore
          .map((item) => item.id)
          .sort()
          .join(",");
        const importOk =
          importPreview.version >= 1 &&
          importPreview.total === beforeImport.length &&
          importPreview.top_level + importPreview.children ===
            importPreview.total &&
          importedTodoCount === importPreview.total &&
          restoredImportCount === beforeImport.length &&
          afterImportRestore.length === beforeImport.length &&
          afterImportRestoreIds === beforeImportIds;
        const archiveCandidate = await service.createTodo({
          title: "归档快照候选",
        });
        await service.setTodoDone(archiveCandidate.id, true);
        await service.setTodoArchived(archiveCandidate.id, true);
        const beforeArchiveClear = await service.listAllTodos();
        const archiveSnapshotCount = beforeArchiveClear.length;
        const archivedBeforeSnapshotClear = (await service.listArchivedTodos())
          .length;
        const clearedArchivedWithSnapshot = await invoke<number>(
          "clear_archived_todos_with_snapshot",
        );
        const archivedAfterSnapshotClear = await service.listArchivedTodos();
        const restoredArchiveCount = await invoke<number>(
          "restore_todos_snapshot",
        );
        const afterArchiveRestore = await service.listAllTodos();
        const archiveSnapshotOk =
          archivedBeforeSnapshotClear > 0 &&
          clearedArchivedWithSnapshot === archivedBeforeSnapshotClear &&
          archivedAfterSnapshotClear.length === 0 &&
          restoredArchiveCount === archiveSnapshotCount &&
          afterArchiveRestore.length === archiveSnapshotCount &&
          afterArchiveRestore.some(
            (item) => item.id === archiveCandidate.id && item.archived,
          );
        const todos = {
          ok:
            createdFirst.title === "写周报" &&
            !createdFirst.done &&
            createdFirst.done_at === null &&
            createdSecond.priority === 3 &&
            createdSecond.tags[0] === "工作" &&
            patched.notes === "备注内容" &&
            patched.due_date === "2026-12-11" &&
            withProgress.progress.length === 1 &&
            withProgress.progress[0].text === "写完一半" &&
            childDone.item.done &&
            childDone.item.done_at !== null &&
            grandchild.parent_id === childA.id &&
            partial.cascaded.length === 0 &&
            parentOnPartial?.done === false &&
            finalStep.cascaded.some(
              (item) => item.id === cascadedParent.id && item.done,
            ) &&
            finalStep.cascaded.some(
              (item) => item.id === grandchild.id && item.done,
            ) &&
            parentAfterCascade?.done === true &&
            parentAfterCascade?.archived === false &&
            grandchildAfterCascade?.done === true &&
            grandchildAfterCascade?.archived === false &&
            summaryAfterCascade.active === 1 &&
            summaryAfterCascade.completed === 5 &&
            summaryAfterCascade.archived === 0 &&
            summaryAfterCascade.done_today >= 1 &&
            summaryAfterCascade.children[cascadedParent.id]?.total === 2 &&
            summaryAfterCascade.children[cascadedParent.id]?.done === 2 &&
            archivedByAction === 5 &&
            archivedAfterAction.length === 5 &&
            archivedAfterAction.every((item) => item.done && item.archived) &&
            completedAfterAction.length === 0 &&
            resolvedAfterCascade.length === 4 &&
            resolvedAfterCascade.some(
              (item) => item.id === grandchild.id && item.done && item.archived,
            ) &&
            resolvedAfterCascade.some(
              (item) =>
                item.id === cascadedParent.id && item.done && item.archived,
            ) &&
            manualParent.manual_complete === true &&
            manualChildDone.cascaded.length === 0 &&
            manualParentAfterChild?.done === false &&
            manualParentDone.item.done &&
            manualParentDone.item.archived === false &&
            manualParentAfterClick?.done === true &&
            manualParentAfterClick?.archived === false &&
            removedManual === 2 &&
            switchUpdated.manual_complete === true &&
            removedSwitch === 1 &&
            removedWithParent === 4 &&
            afterDelete.every((item) => item.id !== grandchild.id) &&
            afterDelete.every((item) => !item.done) &&
            afterDelete.length === 1 &&
            archivedAfterDelete.length === 1 &&
            completedAfterDelete.length === 0 &&
            cleared === 1 &&
            afterClear.length === 1 &&
            completedAfterClear.length === 0 &&
            archivedAfterClear.length === 1 &&
            unarchived.done &&
            unarchived.archived === false &&
            archivedAfterUnarchive.length === 0 &&
            completedAfterUnarchive.length === 1 &&
            archivedAgain === 1 &&
            clearedArchived === 1 &&
            archivedAfterClearArchived.length === 0 &&
            reorderOk &&
            reparentOk &&
            importOk &&
            archiveSnapshotOk,
          created: [createdFirst, createdSecond],
          patched,
          progress: withProgress.progress.length,
          parentOnPartial: parentOnPartial?.done ?? null,
          cascadedOnFinal: finalStep.cascaded.length,
          parentDoneAfterCascade: parentAfterCascade?.done ?? null,
          grandchildDoneAfterCascade: grandchildAfterCascade?.done ?? null,
          summaryAfterCascade,
          archivedByAction,
          archivedAfterAction: archivedAfterAction.length,
          completedAfterAction: completedAfterAction.length,
          resolvedAfterCascade: resolvedAfterCascade.length,
          manualParentOnChildDone: manualParentAfterChild?.done ?? null,
          manualParentAfterClick: manualParentAfterClick?.done ?? null,
          removedManual,
          switchUpdated: switchUpdated.manual_complete ?? null,
          removedSwitch,
          removedWithParent,
          afterDelete: afterDelete.length,
          archivedAfterDelete: archivedAfterDelete.length,
          completedAfterDelete: completedAfterDelete.length,
          cleared,
          afterClear: afterClear.length,
          completedAfterClear: completedAfterClear.length,
          archivedAfterClear: archivedAfterClear.length,
          archivedAfterUnarchive: archivedAfterUnarchive.length,
          completedAfterUnarchive: completedAfterUnarchive.length,
          archivedAgain,
          clearedArchived,
          archivedAfterClearArchived: archivedAfterClearArchived.length,
          reorderedIds,
          reorderOk,
          reparentedParentId: reparented.parent_id,
          reparentDepth,
          reparentSubtrees: reparentedSubtrees.length,
          reparentOk,
          importPreview,
          importedTodoCount,
          restoredImportCount,
          importOk,
          archiveSnapshotCount,
          clearedArchivedWithSnapshot,
          restoredArchiveCount,
          archiveSnapshotOk,
        };
        await invoke("smoke_complete", {
          result: {
            ok:
              interactions.ok &&
              todos.ok &&
              network.today.date === today &&
              network.selection.mode === "auto" &&
              networkSelection.mode === "auto" &&
              networkAfter.selection.mode === "auto" &&
              Array.isArray(archive.network) &&
              Array.isArray(networkAfter.interfaces) &&
              status.paused &&
              !resumed.paused &&
              paused.paused &&
              (archive.schema === "flowdesk-desktop/v1" ||
                archive.schema === "keymouse-desktop/v1") &&
              archive.metadata.length > 0 &&
              archive.activity.length > 0 &&
              report.current.totals.keys === 7 &&
              report.current.totals.clicks === 3 &&
              after.current.totals.total === 10,
            interactions,
            todos,
            network,
            networkSelection,
            networkAfter,
            desktop: service.desktop,
            status,
            resumed,
            paused,
            backupSchema: archive.schema,
            backupDays: archive.metadata.length,
            report,
            after,
          },
        });
      } catch (error) {
        await invoke("smoke_complete", {
          result: { ok: false, error: String(error) },
        });
      }
    })();
  }, []);
  useEffect(() => {
    window.scrollTo(0, 0);
    setSearch("");
  }, [page]);
  useEffect(() => {
    const next = presetRange(range.preset, today);
    if (next) setRange({ ...next, preset: range.preset });
  }, [today]);
  useEffect(() => {
    const root = document.documentElement;
    const strength = 1 - glass / 100;
    const transparency = Math.min(1, Math.max(0, glass / 100));
    const dark = theme === "dark";
    root.dataset.theme = theme;
    const fill = dark ? 0.025 + strength * 0.18 : 0.1 + strength * 0.38;
    const soft = dark ? 0.009 + strength * 0.075 : 0.035 + strength * 0.18;
    const edge = dark ? 0.1 + strength * 0.18 : 0.34 + strength * 0.38;
    const optics = { ...blurOptics(blur), ...frostedOptics(frosted) };
    const saturation = dark ? 118 + transparency * 22 : 124 + transparency * 28;
    // Panels and cards need a floor: at low glass strength the raw fill drops
    // under ~8% white and the page backdrop shows through them.
    const surface = dark
      ? Math.max(0.075, fill + 0.03)
      : Math.max(0.3, fill + 0.06);
    root.style.setProperty("--glass-surface", surface.toFixed(3));
    root.style.setProperty("--glass-surface-soft", (surface * 0.68).toFixed(3));
    root.style.setProperty("--glass-fill", fill.toFixed(3));
    root.style.setProperty("--glass-fill-mid", (fill * 0.72).toFixed(3));
    root.style.setProperty("--glass-fill-soft", soft.toFixed(3));
    root.style.setProperty("--glass-fill-active", (fill * 1.35).toFixed(3));
    root.style.setProperty("--glass-fill-icon", (fill * 1.1).toFixed(3));
    root.style.setProperty("--glass-edge-alpha", edge.toFixed(3));
    root.style.setProperty("--glass-edge-soft", (edge * 0.72).toFixed(3));
    root.style.setProperty("--glass-blur", optics.blur);
    root.style.setProperty("--glass-blur-soft", optics.blurSoft);
    root.style.setProperty("--glass-blur-heavy", optics.blurHeavy);
    root.style.setProperty("--glass-sat", saturation.toFixed(0) + "%");
    root.style.setProperty("--glass-noise", optics.noise);
    root.style.setProperty("--glass-grain-image", optics.grainImage);
    root.classList.toggle("still", still);
    root.classList.toggle("no-blur", blur === 0);
    root.classList.toggle("no-frost", frosted === 0);
    localStorage.setItem("flowdesk-theme-v3", theme);
    localStorage.setItem("flowdesk-glass", String(glass));
    localStorage.setItem("flowdesk-still", String(still));
    localStorage.setItem("flowdesk-blur-strength", String(blur));
    localStorage.setItem("flowdesk-frosted-strength", String(frosted));
    // Retain the legacy flag for compatibility with older versions.
    localStorage.setItem("flowdesk-frosted", String(blur > 0 || frosted > 0));
  }, [theme, glass, still, blur, frosted]);
  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle("panel-window", panelMode);
    if (panelMode) {
      root.dataset.panelRuntime = service.desktop ? "tauri" : "browser";
      document.title = "FlowDesk · 悬浮总览";
    } else {
      delete root.dataset.panelRuntime;
      document.title = "FlowDesk · 输入洞察";
    }
    return () => {
      root.classList.remove("panel-window");
      delete root.dataset.panelRuntime;
    };
  }, [panelMode]);
  // Foreground usage time is a separate dataset with its own SQLite store;
  // fetch it with the report so the apps page can show both metrics side by side.
  // The foreground page has its own day/week/month/year picker, independent of
  // the global range bar (different state, different fetch parameters).
  const [fgPreset, setFgPreset] = useState<FgPreset>("day");
  // Hindsight-style view switch: bars (time distribution) vs pie (share).
  const [fgView, setFgView] = useState<"bars" | "pie">("bars");
  const [fgAnchor, setFgAnchor] = useState(today);
  const previousTodayRef = useRef(today);
  useEffect(() => {
    const previous = previousTodayRef.current;
    previousTodayRef.current = today;
    if (previous === today) return;
    setFgAnchor((anchor) => followTodayAnchor(anchor, previous, today));
  }, [today]);
  const fgRange = useMemo(
    () => fgPresetRange(fgPreset, fgAnchor, today),
    [fgPreset, fgAnchor, today],
  );
  const fgIsCurrent = fgRange.end === today;
  // Single app-icon cache shared by every surface (apps page, overview,
  // floating panel, settings). Fed by both the report and foreground
  // effects below; `""` marks a still-unresolved app that the next report
  // refresh retries. Rust side caches successful resolutions per exe name in
  // memory plus a persistent icons/ dir (apps keep their icon while closed).
  const [appIcons, setAppIcons] = useState<Record<string, string>>({});
  const [fgCatFilter, setFgCatFilter] = useState<string | null>(null);
  // All dashboard data fetching (report / status / foreground) lives in one
  // hook: one set of fetch guards instead of three hand-rolled ones.
  const {
    report,
    foreground,
    status,
    error,
    loading,
    refresh: refreshData,
  } = useDashboardData(range, demo, fgRange, setAppIcons, panelMode);
  useEffect(() => {
    setFgCatFilter(null);
  }, [fgPreset, fgAnchor]);
  useEffect(() => {
    if (
      fgCatFilter &&
      foreground &&
      !foreground.categories.some((entry) => entry.category === fgCatFilter)
    ) {
      setFgCatFilter(null);
    }
  }, [foreground, fgCatFilter]);
  const {
    report: networkReport,
    error: networkError,
    loading: networkLoading,
    refresh: refreshNetwork,
  } = useNetworkReport(range, demo);
  const refreshAll = () => {
    refreshData();
    refreshNetwork();
  };
  // Desktop error toasts are a UI concern; the data-refresh wiring
  // (stats-changed / focus / visibility) lives in useDashboardData.
  useEffect(() => {
    if (!service.desktop) return;
    let disposed = false;
    const offs: (() => void)[] = [];
    const register = (
      promise: Promise<() => void>,
      onRegistered?: () => void,
    ) => {
      void promise.then((off) => {
        // A listen() promise can resolve after this effect has been cleaned
        // up (unmount or StrictMode's double invoke). Unsubscribe immediately
        // instead of leaking a listener that will never be removed.
        if (disposed) {
          off();
          return;
        }
        offs.push(off);
        onRegistered?.();
      });
    };
    register(
      listen<string>("desktop-error", (event) => {
        if (!disposed) setToast("窗口操作失败：" + event.payload);
      }),
    );
    register(
      listen<string>("save-error", (event) => {
        if (disposed) return;
        setToast("保存失败，未退出：" + event.payload);
        // Clear the pending copy so the post-registration drain below does not
        // show the same failure twice.
        void invoke("take_pending_save_error").catch(() => {});
      }),
      () => {
        // Tray mode recreates the main window asynchronously, so save-error may
        // have been emitted before this listener existed. Drain the stored
        // error now that the listener is ready.
        void invoke<string | null>("take_pending_save_error")
          .then((pending) => {
            if (!disposed && pending) {
              setToast("保存失败，未退出：" + pending);
            }
          })
          .catch(() => {});
      },
    );
    return () => {
      disposed = true;
      offs.forEach((off) => off());
    };
  }, []);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 6000);
    return () => clearTimeout(t);
  }, [toast]);
  const act = async (fn: () => Promise<unknown>, success?: string) => {
    setBusy(true);
    try {
      const result = await fn();
      if (success && result !== false) setToast(success);
      refreshAll();
    } catch (e) {
      setToast(String(e));
    } finally {
      setBusy(false);
    }
  };
  const commitReminders = (
    next: service.ReminderSettings,
    success?: string,
  ) => {
    const saved = savedRemindersRef.current;
    if (
      saved.enabled === next.enabled &&
      saved.lead_minutes === next.lead_minutes
    )
      return;
    void act(async () => {
      const updated = await service.setReminderSettings(
        next.enabled,
        next.lead_minutes,
      );
      savedRemindersRef.current = updated;
      setReminders(updated);
    }, success);
  };
  const selectRange = (preset: RangePreset) => {
    const next = presetRange(preset, today);
    if (next) setRange({ ...next, preset });
  };
  // Changing the default also applies to the current workbench range so the
  // choice is visible immediately; custom ranges are never saved as default.
  const applyDefaultRange = (preset: RangePreset) => {
    setDefaultRange(preset);
    selectRange(preset);
    try {
      writeDefaultRangePreset(localStorage, preset);
    } catch {
      // Storage can be unavailable or read-only; the range still applies.
    }
  };
  const openFloatingOverview = () => {
    if (service.desktop) {
      void invoke("open_overview_panel").catch((e) =>
        setToast("无法打开悬浮总览：" + String(e)),
      );
      return;
    }
    const url = new URL(window.location.href);
    url.hash = "panel";
    // We're in the browser branch (no Tauri collector), so without demo data
    // the panel would render nothing but a connection error.
    url.searchParams.set("demo", "1");
    window.open(
      url.toString(),
      "keymouse-overview-panel",
      "popup=yes,width=420,height=680",
    );
  };
  const closeFloatingOverview = () => {
    if (service.desktop) {
      void invoke("hide_overview_panel");
      return;
    }
    if (window.opener && !window.opener.closed) {
      window.close();
      return;
    }
    window.location.hash = "";
  };
  const showMainWindow = () => {
    if (service.desktop) {
      void invoke("show_main_window");
      return;
    }
    if (window.opener && !window.opener.closed) {
      window.opener.focus();
      return;
    }
    window.location.hash = "";
  };
  const minimizeMainWindow = () => {
    if (service.desktop) void invoke("minimize_main_window");
  };
  const toggleMainWindow = () => {
    if (service.desktop) void invoke("toggle_maximize_main_window");
  };
  const hideMainWindow = () => {
    if (service.desktop) void invoke("hide_main_window");
  };
  const chooseImport = () =>
    void act(async () => {
      const text = await service.selectImport();
      if (text) {
        JSON.parse(text);
        setImportText(text);
        setModal("import");
      }
    });
  const current = report?.current;
  // Memoize derived analytics: these scans run on every render otherwise, and
  // this component re-renders on every status tick even when the report is the
  // same object. All depend only on `current`, so they are cheap to cache.
  const {
    peakHourIndex,
    peakHour,
    hasActivity,
    insightApps,
    appConcentration,
    appActiveSeconds,
    overallAppIntensity,
    durationBuckets,
    sessionHourBins,
    loadedSessionSeconds,
  } = useMemo(() => {
    // Single pass over the hourly buckets: the previous code reduced twice and
    // used indexOf(), which reports the first match when hours tie for peak.
    const peakHourIndex = current
      ? current.activity.hourly.reduce(
          (bestIndex, h, i, all) =>
            h.keys + h.clicks > all[bestIndex].keys + all[bestIndex].clicks
              ? i
              : bestIndex,
          0,
        )
      : 0;
    const peakHour = current?.activity.hourly[peakHourIndex];
    const hasActivity = !!current?.activity.hourly.some(
      (h) => h.keys + h.clicks > 0,
    );
    const insightApps = current ? appInsights(current) : [];
    const appConcentration = topShare(
      insightApps.map((app) => app.total),
      3,
    );
    const appActiveSeconds = insightApps.reduce(
      (sum, app) => sum + app.active_seconds,
      0,
    );
    // Same journal-only accounting as the per-app intensity: the leaderboard
    // totals can outrun the journal's deduplicated seconds under low-integrity
    // capture, so headline intensity must not mix the two sources.
    const appInputEvents = insightApps.reduce(
      (sum, app) => sum + app.journal_inputs,
      0,
    );
    const overallAppIntensity = appActiveSeconds
      ? (appInputEvents / appActiveSeconds) * 60
      : 0;
    const durationBuckets = current
      ? sessionBuckets(current.activity.sessions)
      : [];
    const sessionHourBins = current
      ? sessionHours(current.activity.sessions)
      : [];
    const loadedSessionSeconds =
      current?.activity.sessions.reduce(
        (sum, session) => sum + session.active_seconds,
        0,
      ) ?? 0;
    return {
      peakHourIndex,
      peakHour,
      hasActivity,
      insightApps,
      appConcentration,
      appActiveSeconds,
      overallAppIntensity,
      durationBuckets,
      sessionHourBins,
      loadedSessionSeconds,
    };
  }, [current]);
  // One shared search filter for the apps page: the ranking, its empty state,
  // the composition chart, and the intensity chart all show the same subset,
  // so the predicate lives here instead of being repeated four times.
  const visibleApps = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (!needle) return insightApps;
    return insightApps.filter(
      (app) =>
        appName(app.app).toLowerCase().includes(needle) ||
        app.app.toLowerCase().includes(needle),
    );
  }, [insightApps, search]);
  // Ranked view for the ranking list only: sort a copy (never mutate the
  // memoized array in render) then apply the "top N" limit. Charts keep the
  // full search subset.
  const rankedApps = useMemo(() => {
    const apps = [...visibleApps];
    apps.sort((a, b) => {
      if (sort === "active") return b.active_seconds - a.active_seconds;
      if (sort === "intensity")
        return b.inputs_per_minute - a.inputs_per_minute;
      return b[sort] - a[sort];
    });
    return limit ? apps.slice(0, limit) : apps;
  }, [visibleApps, sort, limit]);
  if (panelMode)
    return (
      <FloatingOverview
        report={report}
        status={status}
        loading={loading}
        error={error}
        demo={demo}
        icons={appIcons}
        animateInput={keyAnimation && !still}
        rangePreset={range.preset}
        onRangeChange={selectRange}
        onClose={closeFloatingOverview}
        onOpenMain={showMainWindow}
        networkReport={networkReport}
        networkLoading={networkLoading}
        networkError={networkError}
      />
    );
  const averageSessionSeconds = current?.activity.sessions.length
    ? loadedSessionSeconds / current.activity.sessions.length
    : 0;
  const navLabel =
    page === "settings"
      ? "偏好设置"
      : navigation.find((n) => n.id === page)?.label;
  return (
    <WindowDragRegion className="app-shell">
      <aside className="sidebar" data-window-drag-blank>
        <div className="sidebar-dock" data-window-drag-blank>
          <a
            className="brand"
            href="#"
            onClick={(e) => {
              e.preventDefault();
              setPage("overview");
            }}
          >
            <img
              className="brand-mark-icon"
              src="/static/svg/logo_monitor.svg"
              alt=""
            />
            <span className="brand-copy">
              FlowDesk<small>Input, clarified</small>
            </span>
          </a>
          <nav aria-label="主导航">
            {navigation.map((n) => (
              <button
                key={n.id}
                aria-label={n.label}
                className={page === n.id ? "active" : ""}
                onClick={() => setPage(n.id)}
                aria-current={page === n.id ? "page" : undefined}
              >
                <n.icon size={17} />
                <span>{n.label}</span>
                {page === n.id && <i />}
              </button>
            ))}
          </nav>
        </div>
        <div className="sidebar-bottom" data-window-drag-blank>
          <button
            className={"settings-nav " + (page === "settings" ? "active" : "")}
            onClick={() => setPage("settings")}
          >
            <Settings2 size={17} />
            <span>偏好设置</span>
            <i />
          </button>
          <div className="version">
            <span>FLOWDESK DESKTOP</span>
            <b>v{version}</b>
          </div>
        </div>
      </aside>
      <div className="main-shell" data-window-drag-blank>
        <main data-window-drag-blank>
          <div className="main-corner-tools" data-window-drag-blank>
            <button
              className="secondary-button"
              data-tip="在新窗口中打开悬浮总览"
              aria-label="打开悬浮总览"
              onClick={openFloatingOverview}
            >
              <PictureInPicture2 size={15} />
              <span>悬浮总览</span>
            </button>
            <button
              className="icon-button"
              data-tip="刷新统计"
              aria-label="刷新统计"
              onClick={refreshAll}
            >
              <RefreshCw size={17} className={loading ? "spinning" : ""} />
            </button>
            <button
              className="secondary-button"
              aria-label={status?.paused ? "继续采集" : "暂停采集"}
              disabled={!status || busy || status.capture_enabled === false}
              onClick={() =>
                void act(
                  async () => service.pause(!status!.paused, demo),
                  status?.paused ? "采集已继续" : "采集已暂停",
                )
              }
            >
              {status?.paused ? <Play size={15} /> : <Pause size={15} />}
              <span>{status?.paused ? "继续采集" : "暂停采集"}</span>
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
                    : status.paused
                      ? "采集已暂停"
                      : "采集运行中"}
            </span>
            <div
              className="main-window-controls"
              role="group"
              aria-label="窗口控制"
            >
              <button
                className="main-window-control"
                aria-label="最小化"
                data-tip="最小化"
                onClick={minimizeMainWindow}
              >
                <Minus size={13} />
              </button>
              <button
                className="main-window-control"
                aria-label="最大化或还原"
                data-tip="最大化或还原"
                onClick={toggleMainWindow}
              >
                <Maximize2 size={12} />
              </button>
              <button
                className="main-window-control close"
                aria-label="关闭到托盘"
                data-tip="关闭到托盘"
                onClick={hideMainWindow}
              >
                <X size={14} />
              </button>
            </div>
          </div>
          {status?.capture_enabled === false && (
            <div className="capture-mode-notice" role="status">
              当前为隔离验证模式，未启动键鼠监听器。示例数字不会随真实输入增加；请正常启动应用以采集。
            </div>
          )}
          <div className="page-heading" data-window-drag-blank>
            <div>
              <span className="eyebrow">
                {page === "overview"
                  ? "YOUR INPUT, IN PERSPECTIVE"
                  : (navigation.find((n) => n.id === page)?.en.toUpperCase() ??
                    "PREFERENCES")}
              </span>
              <h1>
                {page === "overview" ? "输入之间，看见你的节奏。" : navLabel}
              </h1>
              <p>
                {page === "overview"
                  ? "从每一次敲击与点击，发现更清晰的工作习惯。"
                  : page === "analytics"
                    ? "不止是计数，让时间、趋势与输入结构一起说话。"
                    : page === "keyboard"
                      ? "查看完整键位、数字小键盘、功能区和鼠标热力分布。"
                      : page === "apps"
                        ? "哪些应用承载了你的输入？用真实活动看清工作分布。"
                        : page === "foreground"
                          ? "应用处于前台的时间——不要求输入，看完就读懂你的屏幕时间。"
                          : page === "network"
                            ? "每日上传与下载总量——低频读取网卡累计字节，只留每天一行。"
                            : page === "sessions"
                              ? "以输入活动划分会话，回看一天中的连续工作片段。"
                              : page === "todos"
                                ? "与统计并排放的本地清单——只存本机，不记录输入内容。"
                                : "把工作台调整成你喜欢的样子。"}
              </p>
            </div>
          </div>
          {demo && (
            <div className="demo-banner">
              <Info size={15} />
              <span>
                <b>演示预览</b> ·
                以下为示例数据，浏览器不会采集全局键鼠，也不会访问你的数据库。
              </span>
              <button onClick={() => applyDemo(false)}>
                退出演示 <X size={14} />
              </button>
            </div>
          )}
          {status?.save_error && (
            <div className="error-banner">
              <Info size={16} />
              <span>
                数据保存失败：{status.save_error}
                。未保存的活动仍保留在内存，请勿强制退出。
              </span>
              <button
                onClick={() =>
                  void act(() => invoke("flush_data"), "已重新保存")
                }
              >
                重试保存
              </button>
            </div>
          )}
          {page !== "settings" && page !== "foreground" && page !== "todos" && (
            <div className="range-bar">
              <div className="range-control">
                {RANGE_PRESETS.map((preset) => (
                  <button
                    key={preset}
                    className={range.preset === preset ? "selected" : ""}
                    aria-pressed={range.preset === preset}
                    onClick={() => selectRange(preset)}
                  >
                    {presetLabel(preset)}
                  </button>
                ))}
                <button
                  className={range.preset === "custom" ? "selected" : ""}
                  aria-pressed={range.preset === "custom"}
                  onClick={() => {
                    setCustom({ start: range.start, end: range.end });
                    setModal("date");
                  }}
                >
                  自定义
                  <ChevronDown size={12} />
                </button>
              </div>
              <div className="range-label">
                <CalendarDays size={14} />
                {range.start.replaceAll("-", ".")} <span>—</span>{" "}
                {range.end.replaceAll("-", ".")}
                <small>本机时间</small>
              </div>
            </div>
          )}
          {page === "settings" ? (
            <>
              <div
                className="settings-tabs"
                role="tablist"
                aria-label="偏好设置分组"
              >
                {settingsTabs.map((tab) => (
                  <button
                    key={tab.key}
                    type="button"
                    role="tab"
                    aria-selected={settingsTab === tab.key}
                    className={settingsTab === tab.key ? "selected" : ""}
                    onClick={() => setSettingsTab(tab.key)}
                  >
                    {tab.label}
                  </button>
                ))}
              </div>
              <div className="settings-tab-panel" role="tabpanel">
                {settingsTab === "appearance" && (
                  <Panel title="外观与体验" eyebrow="MAKE IT YOURS">
                    <div className="setting-row">
                      <div>
                        <b>界面主题</b>
                        <p>黑灰或白灰浅色玻璃，保持一致的信息层级。</p>
                      </div>
                      <div className="theme-toggle">
                        <button
                          className={theme === "dark" ? "selected" : ""}
                          onClick={() => setTheme("dark")}
                        >
                          <Moon size={14} />
                          黑灰
                        </button>
                        <button
                          className={theme === "light" ? "selected" : ""}
                          onClick={() => setTheme("light")}
                        >
                          <Sun size={14} />
                          白灰
                        </button>
                      </div>
                    </div>
                    <div className="setting-row">
                      <div>
                        <b>默认统计时段</b>
                        <p id="default-range-hint">
                          打开工作台时默认选中的统计时段，切换后立即生效并记住选择；悬浮总览仍默认显示今天，自定义区间不会保存为默认。
                        </p>
                      </div>
                      <div
                        className="theme-toggle"
                        role="group"
                        aria-label="默认统计时段"
                        aria-describedby="default-range-hint"
                      >
                        {RANGE_PRESETS.map((preset) => (
                          <button
                            key={preset}
                            type="button"
                            className={
                              defaultRange === preset ? "selected" : ""
                            }
                            aria-pressed={defaultRange === preset}
                            onClick={() => applyDefaultRange(preset)}
                          >
                            {presetLabel(preset)}
                          </button>
                        ))}
                      </div>
                    </div>
                    <div className="setting-row glass-setting">
                      <div>
                        <b>玻璃透明度</b>
                        <p>
                          只调节玻璃表面的通透程度，不影响背景模糊与磨砂颗粒。
                        </p>
                      </div>
                      <div className="glass-control">
                        <output>{glass}%</output>
                        <input
                          className="glass-range"
                          aria-label="玻璃透明度"
                          type="range"
                          min="0"
                          max="90"
                          step="5"
                          value={glass}
                          onChange={(e) => setGlass(Number(e.target.value))}
                        />
                      </div>
                    </div>
                    <div className="setting-row glass-setting">
                      <div>
                        <b>背景模糊</b>
                        <p id="blur-hint">
                          只调节玻璃背后内容的模糊程度；0%
                          完全关闭，不影响颗粒。
                        </p>
                      </div>
                      <div className="glass-control">
                        <output htmlFor="blur-strength">{blur}%</output>
                        <input
                          id="blur-strength"
                          className="glass-range effect-range"
                          aria-label="背景模糊"
                          aria-describedby="blur-hint"
                          aria-valuetext={
                            blur === 0 ? "已关闭（0%）" : `${blur}%`
                          }
                          type="range"
                          min="0"
                          max="100"
                          step="1"
                          value={blur}
                          style={
                            { "--range-progress": `${blur}%` } as CSSProperties
                          }
                          onChange={(e) => setBlur(Number(e.target.value))}
                        />
                      </div>
                    </div>
                    <div className="setting-row glass-setting">
                      <div>
                        <b>磨砂颗粒</b>
                        <p id="frosted-hint">
                          只调节表面颗粒纹理；0% 完全移除颗粒，不影响背景模糊。
                        </p>
                      </div>
                      <div className="glass-control">
                        <output htmlFor="frosted-strength">{frosted}%</output>
                        <input
                          id="frosted-strength"
                          className="glass-range effect-range"
                          aria-label="磨砂颗粒"
                          aria-describedby="frosted-hint"
                          aria-valuetext={
                            frosted === 0 ? "已关闭（0%）" : `${frosted}%`
                          }
                          type="range"
                          min="0"
                          max="100"
                          step="1"
                          value={frosted}
                          style={
                            {
                              "--range-progress": `${frosted}%`,
                            } as CSSProperties
                          }
                          onChange={(e) => setFrosted(Number(e.target.value))}
                        />
                      </div>
                    </div>
                    <div className="setting-row">
                      <div>
                        <b>按键反馈动画</b>
                        <p>
                          按下键盘或鼠标时点亮对应键位；仅热力图可见时启用，托盘模式零动画开销。
                        </p>
                      </div>
                      <button
                        className={"switch " + (keyAnimation ? "on" : "")}
                        role="switch"
                        aria-label="按键反馈动画"
                        aria-checked={keyAnimation}
                        onClick={() => setKeyAnimation(!keyAnimation)}
                      >
                        <i />
                      </button>
                    </div>
                    <div className="setting-row">
                      <div>
                        <b>减少动态效果</b>
                        <p>关闭过渡动效，同时尊重系统辅助偏好。</p>
                      </div>
                      <button
                        className={"switch " + (still ? "on" : "")}
                        role="switch"
                        aria-label="减少动态效果"
                        aria-checked={still}
                        onClick={() => setStill(!still)}
                      >
                        <i />
                      </button>
                    </div>
                    <div className="setting-row">
                      <div>
                        <b>悬浮面板记住位置与大小</b>
                        <p>
                          开启后保留上次拖动的位置和窗口尺寸；关闭则每次打开都固定在主窗口右侧。
                        </p>
                      </div>
                      <div className="setting-row-side">
                        {panelRemember && panelHasSaved && (
                          <button
                            className="secondary-button"
                            disabled={!panelReady}
                            onClick={() =>
                              void act(async () => {
                                await service.resetPanelPlacement();
                                setPanelHasSaved(false);
                              }, "已重置悬浮面板位置，下次打开回到主窗口右侧")
                            }
                          >
                            重置保存的位置
                          </button>
                        )}
                        <button
                          className={"switch " + (panelRemember ? "on" : "")}
                          role="switch"
                          aria-label="悬浮面板记住位置与大小"
                          aria-checked={panelRemember}
                          disabled={!service.desktop || !panelReady}
                          onClick={() =>
                            void act(
                              async () => {
                                const next = !panelRemember;
                                await service.setPanelRemember(next);
                                setPanelRemember(next);
                                if (!next) setPanelHasSaved(false);
                                return true;
                              },
                              panelRemember
                                ? "已改为每次固定位置"
                                : "已开启记住上次位置",
                            )
                          }
                        >
                          <i />
                        </button>
                      </div>
                    </div>
                  </Panel>
                )}
                {settingsTab === "startup" && (
                  <Panel title="启动与系统" eyebrow="AT LOGIN">
                    <div className="setting-row">
                      <div>
                        <b>开机自动启动</b>
                        <p>
                          登录 Windows
                          后自动在系统托盘开始采集，不弹出窗口。写入当前用户注册表的
                          Run 项，不需要管理员权限。
                        </p>
                      </div>
                      <button
                        className={"switch " + (autostart ? "on" : "")}
                        role="switch"
                        aria-label="开机自动启动"
                        aria-checked={autostart}
                        disabled={!service.desktop || !autostartReady}
                        onClick={() =>
                          void act(
                            async () => {
                              const enabled =
                                await service.setAutostart(!autostart);
                              setAutostart(enabled);
                              return enabled === !autostart;
                            },
                            autostart ? "已关闭开机自启动" : "已开启开机自启动",
                          )
                        }
                      >
                        <i />
                      </button>
                    </div>
                    {!service.desktop && (
                      <Note>桌面端可用；浏览器预览无法修改系统启动项。</Note>
                    )}
                  </Panel>
                )}
                {settingsTab === "startup" && (
                  <Panel
                    title="待办提醒"
                    eyebrow="REMINDERS"
                    hint="提醒按截止日期与时间计算；只填日期时算到当天 23:59。已完成的条目不提醒，重启后不再补发已错过的提醒。"
                  >
                    <div className="setting-row">
                      <div>
                        <b>桌面提醒</b>
                        <p>
                          截止时间临近时弹出 Windows
                          通知。窗口收进托盘时同样会提醒；
                          没有窗口可见也不会有任何界面轮询，只在到点的那一刻被唤醒。
                        </p>
                      </div>
                      <button
                        className={"switch " + (reminders.enabled ? "on" : "")}
                        role="switch"
                        aria-label="桌面提醒"
                        aria-checked={reminders.enabled}
                        disabled={!service.desktop || !remindersReady}
                        onClick={() =>
                          commitReminders(
                            {
                              ...reminders,
                              enabled: !reminders.enabled,
                            },
                            reminders.enabled
                              ? "已关闭桌面提醒"
                              : "已开启桌面提醒",
                          )
                        }
                      >
                        <i />
                      </button>
                    </div>
                    <div className="setting-row glass-setting">
                      <div>
                        <b>提前提醒</b>
                        <p>
                          在截止时间前多少分钟先提醒一次；到点本身还会再提醒一次。
                          5–120 分钟。
                        </p>
                      </div>
                      <div className="glass-control">
                        <output>{reminders.lead_minutes} 分钟</output>
                        <input
                          className="glass-range"
                          aria-label="提前提醒分钟数"
                          type="range"
                          min="5"
                          max="120"
                          step="5"
                          value={reminders.lead_minutes}
                          disabled={!service.desktop || !remindersReady}
                          onChange={(e) => {
                            const lead = Number(e.target.value);
                            setReminders({ ...reminders, lead_minutes: lead });
                          }}
                          onPointerUp={() => commitReminders(reminders)}
                          onKeyUp={() => commitReminders(reminders)}
                          onBlur={() => commitReminders(reminders)}
                        />
                      </div>
                    </div>
                  </Panel>
                )}
                {settingsTab === "storage" && (
                  <Panel title="采集与存储" eyebrow="LOCAL FIRST">
                    <dl className="storage-info">
                      <div>
                        <dt>采集状态</dt>
                        <dd>
                          {!status
                            ? "未连接"
                            : status.paused
                              ? "已暂停"
                              : demo
                                ? "演示模式"
                                : "正在采集"}
                        </dd>
                      </div>
                      <div>
                        <dt>监听方式</dt>
                        <dd>{status?.listener ?? "Tauri 原生采集器未连接"}</dd>
                      </div>
                      <div>
                        <dt>进程权限</dt>
                        <dd>{status?.integrity?.label ?? "—"}</dd>
                      </div>
                      <div>
                        <dt>日统计数据库</dt>
                        <dd>{status?.backend ?? "—"}</dd>
                      </div>
                      <div>
                        <dt>活动明细</dt>
                        <dd>本地 SQLite · 分钟粒度</dd>
                      </div>
                      <div>
                        <dt>保存周期</dt>
                        <dd>{status?.save_interval_secs ?? 60} 秒</dd>
                      </div>
                      <div>
                        <dt>最近保存</dt>
                        <dd>
                          {status?.last_saved
                            ? new Date(status.last_saved).toLocaleTimeString(
                                "zh-CN",
                              )
                            : "暂无保存记录"}
                        </dd>
                      </div>
                    </dl>
                    <div className="path-box">
                      {status?.data_dir ?? "桌面端数据保存在 exe 同级目录"}
                    </div>
                    <button
                      className="secondary-button"
                      disabled={!service.desktop || busy}
                      onClick={() =>
                        void act(
                          () => invoke("flush_data"),
                          "已保存到本地数据库",
                        )
                      }
                    >
                      <HardDrive size={15} />
                      立即保存
                    </button>
                  </Panel>
                )}
                {settingsTab === "backup" && (
                  <Panel
                    title="数据备份"
                    eyebrow="YOUR DATA, YOUR CONTROL"
                    hint="分钟活动明细保存在 activity.sqlite，仅本机存储，暂不参与原有 MongoDB 同步。恢复前会再次确认覆盖范围。"
                    className="backup-panel"
                  >
                    <div className="backup-cards">
                      <div>
                        <h3 className="backup-card-title">
                          <HardDrive size={16} aria-hidden="true" />
                          键鼠统计备份
                        </h3>
                        <p className="backup-card-copy">
                          JSON
                          备份包含日统计、应用统计、分钟活动明细、前台时长、每日网络流量与尚未保存的内存数据，数据库保存失败时仍可导出；不包含待办清单、应用分类与偏好设置。CSV
                          导出当前所选时段的日总量与键位计数。
                        </p>
                        <div className="backup-card-actions">
                          <button
                            className="secondary-button"
                            disabled={
                              !report || busy || (!service.desktop && !demo)
                            }
                            onClick={() => setModal("export")}
                          >
                            <Download size={15} />
                            导出备份
                          </button>
                          <button
                            className="secondary-button"
                            disabled={!service.desktop || busy}
                            onClick={chooseImport}
                          >
                            <Upload size={15} />
                            导入 JSON
                          </button>
                        </div>
                      </div>
                      <div>
                        <h3 className="backup-card-title">
                          <ListTodo size={16} aria-hidden="true" />
                          待办清单
                        </h3>
                        <p className="backup-card-copy">
                          Markdown 按时间范围导出为可读清单；JSON
                          导出完整待办数据，导入前先预览条数，确认后整体替换。桌面端导入或“清空已完成”前会保存同一份本地快照，可用“恢复清单快照”撤销最后一次操作。
                        </p>
                        <div className="backup-card-actions">
                          <button
                            className="secondary-button"
                            onClick={() => setModal("todos-export")}
                          >
                            <Download size={15} />
                            导出 Markdown
                          </button>
                          <button
                            className="secondary-button"
                            onClick={async () => {
                              try {
                                const ok = await service.exportTodosFile();
                                if (ok) setToast("待办 JSON 已导出");
                              } catch (e) {
                                setToast("导出失败：" + String(e));
                              }
                            }}
                          >
                            <Download size={15} />
                            导出 JSON
                          </button>
                          <button
                            className="secondary-button"
                            disabled={busy}
                            onClick={() =>
                              void act(async () => {
                                const draft = await service.readTodosImport();
                                if (!draft) return;
                                setTodoImportDraft(draft);
                                setModal("todos-import");
                              })
                            }
                          >
                            <Upload size={15} />
                            导入 JSON
                          </button>
                          <button
                            className="secondary-button"
                            disabled={!service.desktop || busy}
                            onClick={() => setModal("todos-restore")}
                          >
                            <RefreshCw size={15} />
                            恢复清单快照
                          </button>
                        </div>
                      </div>
                    </div>
                  </Panel>
                )}
                {settingsTab === "privacy" && (
                  <Panel
                    title="隐私边界"
                    eyebrow="BUILT TO BE PRIVATE"
                    hint="活动明细仅保存在本机。若手动启用 MongoDB，日统计会按你的配置同步。"
                    className="privacy-panel"
                  >
                    <div className="privacy-summary">
                      <span className="privacy-summary-icon" aria-hidden="true">
                        <ShieldCheck size={24} />
                      </span>
                      <div>
                        <h3>统计行为，不记录内容</h3>
                        <p>只保留输入活动的统计，不读取你的私人内容。</p>
                      </div>
                    </div>
                    <dl className="privacy-boundaries">
                      <div className="privacy-allowed">
                        <dt>
                          <Check size={16} aria-hidden="true" />
                          仅记录统计
                        </dt>
                        <dd>键名计数、点击次数</dd>
                        <dd>滚动方向、应用名称</dd>
                      </div>
                      <div>
                        <dt>
                          <ShieldCheck size={16} aria-hidden="true" />
                          不记录内容
                        </dt>
                        <dd>输入文本、密码</dd>
                        <dd>窗口标题、剪贴板</dd>
                      </div>
                    </dl>
                    <div className="privacy-footer">
                      <p>
                        关闭窗口仅收起至托盘，继续采集。
                        <br />
                        保存并退出才会停止程序。
                      </p>
                      <button
                        className="danger-button"
                        disabled={!service.desktop}
                        onClick={() => setModal("quit")}
                      >
                        <Power size={15} />
                        保存并退出
                      </button>
                    </div>
                  </Panel>
                )}
                {settingsTab === "categories" && (
                  <Panel
                    title="应用分类"
                    eyebrow="CUSTOM CATEGORIES"
                    action={
                      <span className="panel-tag">
                        {number(foreground?.categories.length ?? 0)} 类
                      </span>
                    }
                  >
                    <CategorySettings
                      assignments={foreground?.assignments ?? EMPTY_ASSIGNMENTS}
                      icons={appIcons}
                      onChange={refreshData}
                    />
                  </Panel>
                )}
              </div>
            </>
          ) : page === "todos" ? (
            <TodoPage
              key={demo ? "todos-demo" : "todos-live"}
              onToast={setToast}
            />
          ) : page === "network" ? (
            <NetworkPage
              report={networkReport}
              error={networkError}
              loading={networkLoading}
              demo={demo}
              captureEnabled={status?.capture_enabled}
              onRefresh={refreshAll}
              onToast={setToast}
            />
          ) : loading && !report ? (
            <div className="loading-state">
              <RefreshCw size={24} className="spinning" />
              <p>正在整理你的输入记录…</p>
            </div>
          ) : error ? (
            <div className="connection-state">
              <span className="connection-icon">
                <Keyboard size={34} />
              </span>
              <span className="eyebrow">DESKTOP COLLECTOR</span>
              <h2>
                {service.desktop
                  ? "无法读取统计数据"
                  : "为桌面而生的输入工作台"}
              </h2>
              <p>{error}</p>
              <div className="button-row">
                <button
                  className="primary-button"
                  onClick={() =>
                    service.desktop ? refreshAll() : applyDemo(true)
                  }
                >
                  {service.desktop ? "重试连接" : "打开演示预览"}
                  <ArrowRight size={16} />
                </button>
                {!service.desktop && <code>npm start</code>}
              </div>
              <small>
                真实统计仅由 Tauri 原生采集器提供，预览不会监听你的输入。
              </small>
            </div>
          ) : report && current ? (
            <>
              {page === "overview" && (
                <>
                  <Metrics report={report} />
                  <NetworkOverviewCard
                    report={networkReport}
                    loading={networkLoading}
                    error={networkError}
                    demo={demo}
                    onOpen={() => setPage("network")}
                  />
                  <div className="overview-grid">
                    <Panel
                      className="trend-panel"
                      title={
                        range.preset === "day" ? "一天中的输入节奏" : "输入趋势"
                      }
                      eyebrow="ACTIVITY OVER TIME"
                      action={
                        <span className="panel-tag">
                          {range.preset === "day"
                            ? "24 小时分布"
                            : "与上一时段比较"}
                        </span>
                      }
                    >
                      <div className="trend-summary">
                        <strong>{number(current.totals.total)}</strong>
                        <span>次输入事件</span>
                        <small>键盘 · 点击 · 滚动</small>
                      </div>
                      <TrendChart
                        report={report}
                        daily={range.preset !== "day"}
                      />
                    </Panel>
                    <Panel
                      className="insight-panel"
                      title="节奏洞察"
                      eyebrow="A LITTLE MORE CONTEXT"
                    >
                      <div className="insight-main">
                        <span className="insight-orbit">
                          <Activity size={28} />
                        </span>
                        <h3>
                          {hasActivity ? "你的活跃时段" : "等待第一份活动记录"}
                        </h3>
                        <strong>
                          {hasActivity && peakHour
                            ? `${peakHour.label} — ${String((peakHourIndex + 1) % 24).padStart(2, "0")}:00`
                            : "—"}
                        </strong>
                        <p>
                          所选时段内，输入事件最多的小时。
                          <br />
                          不是生产力评分，只是你的节奏。
                        </p>
                      </div>
                      <div className="insight-stats">
                        <div>
                          <b>{number(current.active_days)}</b>
                          <span>有记录天数</span>
                        </div>
                        <div>
                          <b>
                            {current.activity.keys_per_active_minute.toFixed(1)}
                          </b>
                          <span>键 / 活跃分钟</span>
                        </div>
                      </div>
                      <ViewLink onClick={() => setPage("analytics")}>
                        探索更多趋势
                      </ViewLink>
                    </Panel>
                    <Panel
                      className="keyboard-panel wide-panel"
                      title="键位热力"
                      eyebrow="KEYBOARD HEATMAP"
                      action={
                        <div className="keyboard-panel-tools">
                          <HeatScale />
                          <ViewLink onClick={() => setPage("keyboard")}>
                            完整热力图
                          </ViewLink>
                        </div>
                      }
                    >
                      <KeyboardMap
                        counts={current.counts}
                        liveCounts={current.live_counts}
                        liveStart={report.start}
                        liveEnd={report.end}
                        animateInput={keyAnimation && !still}
                        mainOnly
                        hideFunctionRow
                        showMouseButtons
                        formatCount={keyCapCount}
                      />
                    </Panel>
                    <Panel
                      className="apps-panel wide-panel"
                      title="输入发生在哪里"
                      eyebrow="TOP APPLICATIONS"
                      action={
                        <ViewLink onClick={() => setPage("apps")}>
                          全部
                        </ViewLink>
                      }
                    >
                      <AppList period={current} icons={appIcons} />
                      <div className="panel-footnote">
                        按键与点击总量排行 · 不含滚动
                      </div>
                    </Panel>
                  </div>
                  <div className="footer-note">
                    <ShieldCheck size={13} />
                    <span>数据保留在你的设备 · 无文本内容采集</span>
                    <span>
                      统计截至{" "}
                      {new Date().toLocaleTimeString("zh-CN", {
                        hour: "2-digit",
                        minute: "2-digit",
                      })}
                    </span>
                  </div>
                </>
              )}
              {page === "analytics" && (
                <>
                  <Metrics report={report} />
                  <div className="analytics-grid">
                    <Panel
                      className="wide-panel"
                      title="每日趋势与时段对比"
                      eyebrow="THE BIGGER PICTURE"
                      hint={`前一时段：${report.previous_start} 至 ${report.previous_end}。按相对日序比较，零基期不显示增长百分比。`}
                    >
                      <TrendChart report={report} daily />
                    </Panel>
                    <Panel title="输入结构" eyebrow="INPUT COMPOSITION">
                      <div className="composition">
                        <div
                          className="donut"
                          style={{
                            background: current.totals.total
                              ? "conic-gradient(var(--gold) 0 " +
                                (current.totals.keys / current.totals.total) *
                                  100 +
                                "%,var(--mint) " +
                                (current.totals.keys / current.totals.total) *
                                  100 +
                                "% " +
                                ((current.totals.keys + current.totals.clicks) /
                                  current.totals.total) *
                                  100 +
                                "%,var(--blue) 0)"
                              : "var(--grid)",
                          }}
                        >
                          <div>
                            <strong>{number(current.totals.total)}</strong>
                            <small>总输入事件</small>
                          </div>
                        </div>
                        <div>
                          {[
                            ["键盘输入", current.totals.keys, "gold"],
                            ["鼠标点击", current.totals.clicks, "mint"],
                            ["滚动事件", current.totals.scrolls, "blue"],
                          ].map(([label, value, color]) => (
                            <div
                              className="composition-row"
                              key={String(label)}
                            >
                              <i className={color + "-dot"} />
                              <span>{label}</span>
                              <b>
                                {current.totals.total
                                  ? (
                                      (Number(value) / current.totals.total) *
                                      100
                                    ).toFixed(1)
                                  : "0"}
                                %
                              </b>
                            </div>
                          ))}
                        </div>
                      </div>
                    </Panel>
                    <Panel title="24 小时活动分布" eyebrow="FIND YOUR RHYTHM">
                      <TrendChart report={report} />
                    </Panel>
                    <Panel
                      className="method-panel wide-panel"
                      title="统计方法与覆盖"
                      eyebrow="NO MAGIC NUMBERS"
                      hint="旧数据库没有分钟明细，不能回填历史活跃时长。活跃秒数跨应用去重；速率是输入计数，不能等同于 WPM 或专注时长。"
                    >
                      <dl className="storage-info">
                        <div>
                          <dt>分钟明细开始记录</dt>
                          <dd>
                            {current.activity.coverage_start ?? "尚未产生输入"}
                          </dd>
                        </div>
                        <div>
                          <dt>有输入的分钟数</dt>
                          <dd>{number(current.activity.active_minutes)}</dd>
                        </div>
                        <div>
                          <dt>输入会话数</dt>
                          <dd>{number(current.activity.session_count)}</dd>
                        </div>
                        <div>
                          <dt>峰值点击速率</dt>
                          <dd>{number(current.peak_cps)} 次 / 秒</dd>
                        </div>
                        <div>
                          <dt>会话内最长活跃时间</dt>
                          <dd>
                            {duration(current.activity.longest_session_seconds)}
                          </dd>
                        </div>
                      </dl>
                    </Panel>
                  </div>
                </>
              )}
              {page === "keyboard" && (
                <>
                  <div className="input-summary">
                    <div>
                      <Keyboard size={20} />
                      <b>{number(current.totals.keys)}</b>
                      <span>键盘输入</span>
                    </div>
                    <div>
                      <Mouse size={20} />
                      <b>{number(current.totals.clicks)}</b>
                      <span>鼠标点击</span>
                    </div>
                    <div>
                      <Activity size={20} />
                      <b>{number(current.totals.scrolls)}</b>
                      <span>滚动事件</span>
                    </div>
                  </div>
                  <Panel
                    title="完整键鼠热力分布"
                    eyebrow="FULL INPUT MAP"
                    hint="完整热力页包含 F 区、导航/方向键、数字小键盘和鼠标全部热区；总览只保留主键盘与鼠标输入摘要。"
                    action={
                      <span className="panel-tag">
                        全键盘 · 小键盘 · 鼠标全量
                      </span>
                    }
                  >
                    <KeyboardMap
                      counts={current.counts}
                      liveCounts={current.live_counts}
                      liveStart={report.start}
                      liveEnd={report.end}
                      animateInput={keyAnimation && !still}
                      formatCount={keyCapCount}
                    />
                  </Panel>
                  <div className="analytics-grid">
                    <Panel
                      title="键位排行"
                      eyebrow="KEY FREQUENCY"
                      className="wide-panel"
                      action={
                        <div className="ranking-tools">
                          <span className="panel-tag">前 12 个 · 两行排列</span>
                          <label className="search-box">
                            <Search size={13} aria-hidden="true" />
                            <input
                              aria-label="搜索键名"
                              placeholder="搜索键名"
                              value={search}
                              onChange={(e) => setSearch(e.target.value)}
                            />
                          </label>
                        </div>
                      }
                    >
                      <KeyRanking
                        counts={current.counts}
                        limit={12}
                        search={search}
                      />
                    </Panel>
                  </div>
                </>
              )}
              {page === "apps" && (
                <>
                  <div className="app-overview">
                    <div>
                      <span>使用应用</span>
                      <strong>
                        {number(insightApps.length)}
                        <small>个</small>
                      </strong>
                    </div>
                    <div>
                      <span>前三应用集中度</span>
                      <strong>
                        {appConcentration.toFixed(1)}
                        <small>%</small>
                      </strong>
                    </div>
                    <div>
                      <span>平均输入强度</span>
                      <strong>
                        {overallAppIntensity.toFixed(1)}
                        <small>次/活跃分钟</small>
                      </strong>
                    </div>
                    <div>
                      <span>主力应用</span>
                      <strong className="text-value">
                        {insightApps[0] ? appName(insightApps[0].app) : "暂无"}
                      </strong>
                    </div>
                  </div>
                  <Panel
                    className="wide-panel"
                    title="应用输入排行"
                    eyebrow="WHERE YOUR INPUT GOES"
                    hint="应用名称取自前台进程，不记录窗口标题。输入强度按应用内输入的活跃秒计算；活跃时长不等于应用运行时长。"
                    action={
                      <div className="app-panel-tools">
                        <span className="panel-tag">
                          {insightApps.length} 个应用
                        </span>
                        <label className="search-box app-search">
                          <Search size={13} aria-hidden="true" />
                          <input
                            aria-label="搜索应用"
                            placeholder="搜索应用"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                          />
                        </label>
                        <DropdownSelect
                          ariaLabel="显示数量"
                          value={limit}
                          options={limitOptions.map((value) => ({
                            value,
                            label: limitLabel(value),
                          }))}
                          onChange={setLimit}
                          triggerLabel={limitLabel(limit)}
                        />
                        <DropdownSelect
                          ariaLabel="应用排序"
                          value={sort}
                          options={sortOptions}
                          onChange={setSort}
                        />
                      </div>
                    }
                  >
                    <div className="app-ranking">
                      {rankedApps.map((app, i) => (
                        <article className="app-ranking-row" key={app.app}>
                          <span className="app-rank-index">{i + 1}</span>
                          <div className="app-rank-app">
                            <AppIcon
                              app={app.app}
                              icon={appIcons[app.app]}
                              letterClass={"app-avatar app-" + (i % 5)}
                              iconClass="app-rank-icon"
                            />
                            <div>
                              <b>{appName(app.app)}</b>
                              <small>{app.app}</small>
                            </div>
                          </div>
                          <div className="app-rank-stat">
                            <span>键盘输入</span>
                            <b>{number(app.keys)}</b>
                          </div>
                          <div className="app-rank-stat">
                            <span>鼠标点击</span>
                            <b>{number(app.clicks)}</b>
                          </div>
                          <div className="app-rank-share">
                            <div>
                              <span>输入占比</span>
                              <b>{app.share.toFixed(1)}%</b>
                            </div>
                            <div className="app-bar">
                              <i style={{ width: app.share + "%" }} />
                            </div>
                          </div>
                          <div className="app-rank-stat app-rank-time">
                            <span>
                              输入活跃 <b>{duration(app.active_seconds)}</b>
                            </span>
                            <small>
                              {app.inputs_per_minute.toFixed(1)} 次/分
                            </small>
                          </div>
                        </article>
                      ))}
                    </div>
                    {!visibleApps.length && <Empty text="没有匹配的应用记录" />}
                  </Panel>
                  <div className="analytics-grid app-analysis-grid">
                    <Panel title="应用输入构成" eyebrow="INPUT FINGERPRINTS">
                      <AppComposition apps={visibleApps} icons={appIcons} />
                    </Panel>
                    <Panel title="活跃投入与输入强度" eyebrow="TIME VS. VOLUME">
                      <AppIntensity apps={visibleApps} icons={appIcons} />
                    </Panel>
                  </div>
                </>
              )}
              {page === "foreground" && (
                <>
                  {/* 主图卡片：Hindsight 式卡片头（标题 + 时段/占比切换 + 周期导航）+ 图表 + 图例 */}
                  <Panel
                    className="wide-panel fg-main-card"
                    title={fgPreset === "year" ? "年度前台时长" : "前台时长"}
                    eyebrow="FOREGROUND SCREEN TIME"
                    hint="前台占用 = 应用处于焦点的时间，不要求有键鼠输入；空闲超过 3 分钟或系统睡眠不计入。与「应用洞察」页的输入活跃是两种口径，互不混用。仅记录进程名，不读取窗口标题。"
                    action={
                      <div className="fg-card-actions">
                        {fgPreset === "year" && <FgHeatLegend />}
                        {fgPreset !== "year" && (
                          <div
                            className="fg-view-toggle"
                            role="group"
                            aria-label="图表视图"
                          >
                            <button
                              className={fgView === "bars" ? "selected" : ""}
                              aria-pressed={fgView === "bars"}
                              onClick={() => setFgView("bars")}
                            >
                              <BarChart3 size={14} /> 时段
                            </button>
                            <button
                              className={fgView === "pie" ? "selected" : ""}
                              aria-pressed={fgView === "pie"}
                              onClick={() => setFgView("pie")}
                            >
                              <PieChart size={14} /> 占比
                            </button>
                          </div>
                        )}
                        <div
                          className="fg-range-control"
                          role="group"
                          aria-label="前台时长统计维度"
                        >
                          {FG_PRESETS.map((preset) => (
                            <button
                              key={preset}
                              className={fgPreset === preset ? "selected" : ""}
                              aria-pressed={fgPreset === preset}
                              onClick={() => {
                                setFgPreset(preset);
                                setFgAnchor(today);
                              }}
                            >
                              {fgPresetLabel(preset)}
                            </button>
                          ))}
                        </div>
                        <div
                          className="fg-range-nav"
                          role="group"
                          aria-label="周期导航"
                        >
                          <button
                            aria-label="上一时段"
                            onClick={() =>
                              setFgAnchor((a) => shiftFgAnchor(fgPreset, a, -1))
                            }
                          >
                            <ChevronLeft size={14} />
                          </button>
                          <button
                            className="fg-period-pill"
                            disabled={fgIsCurrent}
                            data-tip={fgIsCurrent ? undefined : "回到当前时段"}
                            onClick={() => setFgAnchor(today)}
                          >
                            {fgRangeLabel(fgPreset, fgRange.start, fgRange.end)}
                          </button>
                          <button
                            aria-label="下一时段"
                            disabled={fgIsCurrent}
                            onClick={() =>
                              setFgAnchor((a) => shiftFgAnchor(fgPreset, a, 1))
                            }
                          >
                            <ChevronRight size={14} />
                          </button>
                        </div>
                      </div>
                    }
                  >
                    {foreground && foreground.total_seconds > 0 ? (
                      <>
                        {fgPreset === "year" ? (
                          <YearHeatmap days={foreground.by_date} />
                        ) : fgView === "pie" ? (
                          <div className="fg-donut-row">
                            <CategoryDonut
                              categories={foreground.categories}
                              total={foreground.total_seconds}
                            />
                            <div className="fg-donut-legend">
                              <ForegroundCategories
                                categories={foreground.categories}
                                total={foreground.total_seconds}
                              />
                            </div>
                          </div>
                        ) : fgPreset === "day" ? (
                          <HourStackChart hours={foreground.by_hour} />
                        ) : (
                          <DayStackChart
                            days={foreground.by_date}
                            start={fgRange.start}
                            end={fgRange.end}
                            labelMode={fgPreset === "week" ? "weekday" : "date"}
                          />
                        )}
                        {fgPreset !== "year" && fgView === "bars" && (
                          <div className="fg-legend" aria-label="分类图例">
                            {foreground.categories.map((cat) => (
                              <span key={cat.category}>
                                <i
                                  style={{ background: fgColor(cat.category) }}
                                />
                                {fgLabel(cat.category)}
                              </span>
                            ))}
                          </div>
                        )}
                      </>
                    ) : (
                      <Empty text="暂无前台占用记录（采集器启动后每 5 秒采样一次）" />
                    )}
                  </Panel>

                  {/* 总览小卡：总时长 / 应用数 / 天数 */}
                  <div className="fg-overview-cards">
                    <div className="fg-overview-card">
                      <span>前台总时长</span>
                      <strong>
                        {duration(foreground?.total_seconds ?? 0)}
                      </strong>
                    </div>
                    <div className="fg-overview-card">
                      <span>占用应用</span>
                      <strong>
                        {number(foreground?.apps.length ?? 0)}
                        <small>个</small>
                      </strong>
                    </div>
                    <div className="fg-overview-card">
                      <span>覆盖天数</span>
                      <strong>
                        {number(foreground?.by_date.length ?? 0)}
                        <small>天</small>
                      </strong>
                    </div>
                  </div>

                  {/* 双列排行卡片：最常用应用 | 最常用分类 */}
                  <div className="fg-ranking-grid">
                    <Panel
                      title="最常占用应用"
                      eyebrow="TOP APPLICATIONS"
                      action={
                        fgCatFilter ? (
                          <button
                            className="fg-filter-clear"
                            onClick={() => setFgCatFilter(null)}
                          >
                            清除分类筛选
                          </button>
                        ) : undefined
                      }
                    >
                      {foreground && foreground.apps.length > 0 ? (
                        <ForegroundRanking
                          apps={foreground.apps}
                          total={foreground.total_seconds}
                          icons={appIcons}
                          filterCategory={fgCatFilter}
                        />
                      ) : (
                        <Empty text="暂无应用记录" />
                      )}
                    </Panel>
                    <Panel title="最常占用分类" eyebrow="TOP CATEGORIES">
                      {foreground && foreground.categories.length > 0 ? (
                        <ForegroundCategories
                          categories={foreground.categories}
                          total={foreground.total_seconds}
                          selected={fgCatFilter}
                          onSelect={setFgCatFilter}
                        />
                      ) : (
                        <Empty text="暂无分类记录" />
                      )}
                    </Panel>
                  </div>
                </>
              )}{" "}
              {page === "sessions" && (
                <>
                  <div className="session-overview">
                    <div>
                      <span>输入会话</span>
                      <strong>
                        {number(current.activity.session_count)}
                        <small>段</small>
                      </strong>
                    </div>
                    <div>
                      <span>累计输入活跃</span>
                      <strong>
                        {duration(current.activity.active_seconds)}
                      </strong>
                    </div>
                    <div>
                      <span>平均每段活跃</span>
                      <strong>{duration(averageSessionSeconds)}</strong>
                    </div>
                    <div>
                      <span>单会话最长活跃</span>
                      <strong>
                        {duration(current.activity.longest_session_seconds)}
                      </strong>
                    </div>
                  </div>
                  <div className="analytics-grid session-analysis-grid">
                    <Panel
                      title="会话时长分布"
                      eyebrow="SESSION SHAPE"
                      hint="按每段会话的输入活跃时长分组；会话跨度包含停顿，不作为专注时间。"
                    >
                      <SessionDuration buckets={durationBuckets} />
                    </Panel>
                    <Panel
                      title="会话开始时段"
                      eyebrow="WHEN YOU BEGIN"
                      hint="按本机时间统计最近返回的会话，用于观察开始工作的高频时段。"
                    >
                      <SessionHours bins={sessionHourBins} />
                    </Panel>
                  </div>
                  <Panel
                    className="wide-panel"
                    title="活动时间线"
                    eyebrow="MOMENTS OF INPUT"
                    hint="连续 5 分钟无输入则划分为新会话。时间边界精确到分钟，活跃时长只累加有输入的秒；不将会话跨度当成专注时间。"
                    action={
                      <span className="panel-tag">
                        最近 {current.activity.sessions.length} 段
                      </span>
                    }
                  >
                    {current.activity.sessions.length ? (
                      <div className="session-timeline-list">
                        {current.activity.sessions.map((s, i) => (
                          <article className="session-row" key={s.start + i}>
                            <div className="timeline-dot" />
                            <div className="session-time">
                              <b>
                                {new Date(s.start).toLocaleTimeString("zh-CN", {
                                  hour: "2-digit",
                                  minute: "2-digit",
                                })}{" "}
                                —{" "}
                                {new Date(s.end).toLocaleTimeString("zh-CN", {
                                  hour: "2-digit",
                                  minute: "2-digit",
                                })}
                              </b>
                              <small>
                                {new Date(s.start).toLocaleDateString("zh-CN")}
                              </small>
                            </div>
                            <div className="session-stat">
                              <Keyboard size={15} />
                              {number(s.keys)}
                              <small>次按键</small>
                            </div>
                            <div className="session-stat">
                              <Mouse size={15} />
                              {number(s.clicks)}
                              <small>次点击</small>
                            </div>
                            <span className="session-duration">
                              <Clock3 size={14} />
                              {duration(s.active_seconds)} 活跃
                            </span>
                          </article>
                        ))}
                      </div>
                    ) : (
                      <Empty
                        text="还没有活动会话"
                        detail="采集器收到输入后，会自动生成分钟级活动记录。"
                      />
                    )}
                  </Panel>
                </>
              )}
            </>
          ) : null}
        </main>
      </div>
      {toast && (
        <div role="status" className="toast">
          <Info size={16} />
          <span>{toast}</span>
          <button aria-label="关闭提示" onClick={() => setToast("")}>
            <X size={14} />
          </button>
        </div>
      )}
      {modal === "date" && (
        <Dialog title="选择统计时段" onClose={() => setModal(null)}>
          <p>最多查询 366 天，与前一等长时段自动比较。</p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const data = new FormData(e.currentTarget);
              const start = String(data.get("start")),
                end = String(data.get("end"));
              if (
                !isValidDateKey(start) ||
                !isValidDateKey(end) ||
                start > end ||
                end > today ||
                (new Date(end).getTime() - new Date(start).getTime()) /
                  86400000 >
                  365
              ) {
                setToast("请选择有效日期范围，且不要超过 366 天。");
                return;
              }
              setRange({ start, end, preset: "custom" });
              setModal(null);
            }}
          >
            <div className="date-fields">
              <label>
                开始日期
                <DateField
                  ariaLabel="开始日期"
                  name="start"
                  value={custom.start}
                  max={today}
                />
              </label>
              <label>
                结束日期
                <DateField
                  ariaLabel="结束日期"
                  name="end"
                  value={custom.end}
                  max={today}
                />
              </label>
            </div>
            <button type="submit" className="primary-button">
              应用时段
            </button>
          </form>
        </Dialog>
      )}
      {modal === "todos-export" && (
        <Dialog title="导出待办清单" onClose={() => setModal(null)}>
          <p>
            每行一项，仅保留完成时间；子项与进展按层级缩进。选择时间范围后只导出有活动的项目。
          </p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const data = new FormData(e.currentTarget);
              const start = String(data.get("start"));
              const end = String(data.get("end"));
              if (
                !isValidDateKey(start) ||
                !isValidDateKey(end) ||
                start > end
              ) {
                setToast("请选择有效的日期范围。");
                return;
              }
              setTodoExportRange({ start, end });
              setBusy(true);
              void service
                .exportTodosMarkdown({ start, end })
                .then((ok) => {
                  if (ok) {
                    setToast("待办清单已导出为 Markdown");
                    setModal(null);
                  }
                })
                .catch((e) => setToast("导出失败：" + String(e)))
                .finally(() => setBusy(false));
            }}
          >
            <div className="date-fields">
              <label>
                开始日期
                <DateField
                  ariaLabel="待办导出开始日期"
                  name="start"
                  value={todoExportRange.start}
                  max={today}
                />
              </label>
              <label>
                结束日期
                <DateField
                  ariaLabel="待办导出结束日期"
                  name="end"
                  value={todoExportRange.end}
                  max={today}
                />
              </label>
            </div>
            <div className="button-row">
              <button type="submit" className="primary-button" disabled={busy}>
                <Download size={15} />
                导出 Markdown
              </button>
              <button
                type="button"
                className="secondary-button"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const ok = await service.exportTodosMarkdown(null);
                    if (ok) {
                      setToast("待办清单已导出为 Markdown");
                      setModal(null);
                    }
                  } catch (e) {
                    setToast("导出失败：" + String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                导出全部
              </button>
            </div>
          </form>
        </Dialog>
      )}
      {modal === "todos-import" && todoImportDraft && (
        <Dialog title="确认导入待办" onClose={() => setModal(null)}>
          <p>
            文件版本 {todoImportDraft.preview.version} · 顶层{" "}
            {todoImportDraft.preview.top_level} / 子项{" "}
            {todoImportDraft.preview.children} / 共{" "}
            {todoImportDraft.preview.total} 条
          </p>
          <Note>
            导入会用文件内容整体替换当前清单。导入前会自动保存一份本地快照；如果结果不对，可以用“恢复清单快照”撤销。浏览器演示只预览数量，不会写入本地数据。
          </Note>
          <div className="button-row">
            <button className="secondary-button" onClick={() => setModal(null)}>
              取消
            </button>
            <button
              className="primary-button"
              disabled={busy}
              onClick={() =>
                void act(async () => {
                  await service.commitTodosImport(todoImportDraft.text);
                  setTodoImportDraft(null);
                  setModal(null);
                  return true;
                }, "待办已导入")
              }
            >
              确认导入
            </button>
          </div>
        </Dialog>
      )}
      {modal === "todos-restore" && (
        <Dialog title="恢复待办清单快照？" onClose={() => setModal(null)}>
          <Note>
            这会用上一次导入或“清空已完成”前的待办清单覆盖当前清单。快照只有一份，之后的操作会覆盖它；如果那之后又添加了待办，先导出一份当前清单再继续。
          </Note>
          <div className="button-row">
            <button className="secondary-button" onClick={() => setModal(null)}>
              取消
            </button>
            <button
              className="primary-button"
              disabled={busy}
              onClick={() =>
                void act(async () => {
                  await service.restoreTodosSnapshot();
                  setModal(null);
                }, "已恢复待办清单快照")
              }
            >
              确认恢复
            </button>
          </div>
        </Dialog>
      )}
      {modal === "export" && (
        <Dialog title="导出你的数据" onClose={() => setModal(null)}>
          <p>选择适合你的格式。导出文件可能包含应用活动统计，请妥善保存。</p>
          <button
            className="export-option"
            disabled={busy}
            onClick={() =>
              void act(async () => {
                const ok = await service.exportFile(report!, demo, "json");
                if (ok) setModal(null);
                return ok;
              }, "JSON 备份已导出")
            }
          >
            <span className="file-icon">JSON</span>
            <div>
              <b>{demo ? "演示数据快照" : "键鼠统计备份"}</b>
              <small>
                {demo
                  ? "仅示例数据，不可导入真实数据库"
                  : "历史日统计 + 分钟活动明细 + 前台时长 + 网络流量 + 未保存数据，可恢复"}
              </small>
            </div>
            <ArrowUpRight size={18} />
          </button>
          <button
            className="export-option"
            disabled={busy}
            onClick={() =>
              void act(async () => {
                const ok = await service.exportFile(report!, demo, "csv");
                if (ok) setModal(null);
                return ok;
              }, "CSV 统计报表已导出")
            }
          >
            <span className="file-icon">CSV</span>
            <div>
              <b>当前时段统计报表</b>
              <small>
                {range.start} — {range.end} · 日总量与键位计数
              </small>
            </div>
            <ArrowUpRight size={18} />
          </button>
        </Dialog>
      )}
      {modal === "import" && (
        <Dialog title="确认恢复备份" onClose={() => setModal(null)}>
          <Note>
            导入将替换文件中所含日期的日统计、每日网络流量、分钟活动明细与前台应用时长。文件以外的记录不会删除。请先导出一份当前的键鼠统计备份。
          </Note>
          <p>
            重复恢复同一备份不会叠加计数。旧格式备份没有分钟活动记录，不会凭空补齐活跃时长。
          </p>
          <div className="button-row">
            <button className="secondary-button" onClick={() => setModal(null)}>
              取消
            </button>
            <button
              className="primary-button"
              disabled={busy}
              onClick={() =>
                void act(async () => {
                  await invoke("import_data", { text: importText });
                  setModal(null);
                }, "备份已恢复")
              }
            >
              确认恢复
            </button>
          </div>
        </Dialog>
      )}
      {modal === "quit" && (
        <Dialog title="保存并退出 FlowDesk？" onClose={() => setModal(null)}>
          <p>
            退出将停止键鼠采集，并将尚未保存的数据写入数据库。只关闭窗口则会收起到托盘，继续在后台统计。
          </p>
          <div className="button-row">
            <button className="secondary-button" onClick={() => setModal(null)}>
              留在工作台
            </button>
            <button
              className="primary-button"
              onClick={() => void invoke("quit_app")}
            >
              保存并退出
            </button>
          </div>
        </Dialog>
      )}
    </WindowDragRegion>
  );
}
