import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  CalendarDays,
  Check,
  ChevronDown,
  ChevronRight,
  PanelRightOpen,
  LayoutDashboard,
  LayoutGrid,
  ListTodo,
  LoaderCircle,
  Pencil,
  Plus,
  Search,
  Trash2,
  X,
} from "lucide-react";
import * as service from "./service";
import type { TodoItem } from "./types";
import { Empty, Note, Panel, DropdownSelect } from "./components";
import TodoDetail from "./TodoDetail";
import TodoWorkbench from "./TodoWorkbench";
import TodoCalendar from "./TodoCalendar";
import TodoQuadrants from "./TodoQuadrants";
import {
  TODO_TITLE_MAX,
  buildTodoTree,
  canToggleTodoChildren,
  childProgress,
  dueState,
  filterTodos,
  formatChildView,
  formatDueLabel,
  isTodoRowDoubleClickTarget,
  parseChildView,
  splitTodos,
  TODO_CHILD_PREVIEW_LIMITS,
  TODO_CHILD_VIEW_KEY,
  todoStats,
  todayKeyOf,
  validateTodoTitle,
  visibleTodoChildren,
} from "./todos";

function TodoDeleteDialog({
  title,
  message,
  onCancel,
  onConfirm,
}: {
  title: string;
  message: string;
  onCancel: () => void;
  onConfirm: () => void;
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
      aria-label={title}
      onCancel={(e) => { e.preventDefault(); onCancel(); }}
      onClick={(e) => { if (e.target === e.currentTarget) onCancel(); }}
    >
      <div className="dialog-heading">
        <h2>{title}</h2>
        <button className="icon-button" aria-label="关闭对话框" onClick={onCancel}>
          <X size={18} />
        </button>
      </div>
      <p className="todo-delete-warning">{message}</p>
      <div className="todo-delete-actions">
        <button type="button" className="secondary-button" onClick={onCancel}>取消</button>
        <button type="button" className="danger-button" onClick={onConfirm}>确认删除</button>
      </div>
    </dialog>
  );
}

type TodoTab = "workbench" | "calendar" | "quadrants" | "list";

const TABS: { key: TodoTab; label: string; icon: typeof LayoutDashboard }[] = [
  { key: "workbench", label: "工作台", icon: LayoutDashboard },
  { key: "calendar", label: "日历", icon: CalendarDays },
  { key: "quadrants", label: "四象限", icon: LayoutGrid },
  { key: "list", label: "清单", icon: ListTodo },
];

/**
 * To-do area. Unlike every other page this one owns no collected data, so it
 * keeps its own fetch state and never goes through useDashboardData (which is
 * driven by input revisions). The backend returns a stable base order and the
 * optional sort dropdown reorders a copy in memory only — the file on disk is
 * never rewritten by a sort toggle.
 */
export default function TodoPage() {
  const [tab, setTab] = useState<TodoTab>("workbench");
  const [items, setItems] = useState<TodoItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [draft, setDraft] = useState("");
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [detailId, setDetailId] = useState<string | null>(null);
  const [deleteId, setDeleteId] = useState<string | null>(null);
  const [smartView, setSmartView] = useState<"all" | "today" | "important" | "planned" | "completed">("all");
  const [sortBy, setSortBy] = useState<"smart" | "date" | "priority" | "title">("smart");
  const [detailTab, setDetailTab] = useState<"detail" | "subs" | "progress">(
    "detail",
  );
  const [childView, setChildView] = useState(() =>
    service.todosDemo
      ? { mode: "collapsed" as const }
      : parseChildView(localStorage.getItem(TODO_CHILD_VIEW_KEY)),
  );
  const [expandedParents, setExpandedParents] = useState<string[]>([]);
  const childViewOptions = [
    { value: "collapsed", label: "折叠子项" },
    ...TODO_CHILD_PREVIEW_LIMITS.map((limit) => ({
      value: `first:${limit}`,
      label: `显示前 ${limit} 个`,
    })),
    { value: "hidden", label: "隐藏子项" },
    { value: "all", label: "显示全部" },
  ];
  const childViewValue =
    childView.mode === "first"
      ? `first:${childView.limit}`
      : childView.mode;
  const changeChildView = (value: string) => {
    const next = value.startsWith("first:")
      ? { mode: "first" as const, limit: Number(value.slice(6)) }
      : {
          mode: value as "collapsed" | "hidden" | "all",
        };
    setChildView(next);
    setExpandedParents([]);
    if (!service.todosDemo) {
      try {
        localStorage.setItem(TODO_CHILD_VIEW_KEY, formatChildView(next));
      } catch {
        // Private-mode storage can throw; the view still works for this session.
      }
    }
  };
  const toggleParent = (id: string) => {
    if (busy) return;
    setExpandedParents((prev) =>
      prev.includes(id) ? prev.filter((entry) => entry !== id) : [...prev, id],
    );
  };
  const openDetail = (id: string, tab: "detail" | "subs" | "progress" = "detail") => {
    setDetailTab(tab);
    setDetailId(id);
  };

  const reload = useCallback(async () => {
    // Browser preview calls listTodos too: it returns deterministic fixtures
    // under ?todos-demo=1 (or localStorage), otherwise [] — so the same render
    // path is exercised for visual verification without touching desktop data.
    try {
      setItems(await service.listTodos());
      setError("");
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    try {
      await fn();
      await reload();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const add = () => {
    const invalid = validateTodoTitle(draft);
    if (invalid) {
      setError(invalid);
      return;
    }
    const title = draft.trim();
    // Clear the box only after the write landed: a failed save keeps the text
    // the user just typed instead of dropping it on the floor.
    setBusy(true);
    setError("");
    void service
      .createTodo({ title })
      .then(() => {
        setDraft("");
        return reload();
      })
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };


  const saveEdit = (item: TodoItem) => {
    const invalid = validateTodoTitle(editDraft);
    if (invalid) {
      setError(invalid);
      return;
    }
    const title = editDraft.trim();
    setEditingId(null);
    if (title === item.title) return;
    void run(() => service.updateTodo(item.id, { title }));
  };

  const stats = todoStats(items);
  const byId = useMemo(() => new Map(items.map((i) => [i.id, i])), [items]);
  const detail = detailId ? byId.get(detailId) ?? null : null;

  const deleteItem = (item: TodoItem) => {
    const hasChildren = items.some((candidate) => candidate.parent_id === item.id);
    if (hasChildren && deleteId !== item.id) {
      setDeleteId(item.id);
      return;
    }
    setDeleteId(null);
    void run(async () => {
      await service.deleteTodo(item.id);
      if (detailId === item.id) setDetailId(null);
    });
  };

  const toggle = (item: TodoItem) =>
    void run(() => service.setTodoDone(item.id, !item.done));

  const rowActions = (item: TodoItem) => (
    <div className="todo-actions">
      <button
        type="button"
        aria-label="打开详情"
        disabled={busy}
        onClick={() => openDetail(item.id)}
      >
        <PanelRightOpen size={13} />
      </button>
      <button
        type="button"
        aria-label="编辑标题"
        disabled={busy}
        onClick={() => {
          setEditingId(item.id);
          setEditDraft(item.title);
          setError("");
        }}
      >
        <Pencil size={13} />
      </button>
      <button
        type="button"
        aria-label="删除待办"
        disabled={busy}
        onClick={() => deleteItem(item)}
      >
        <Trash2 size={13} />
      </button>
    </div>
  );

  const listRow = (
    item: TodoItem,
    children: TodoItem[],
    groupExpanded = false,
  ) => {
    const ratio = childProgress(children);
    const state = dueState(item);
    const canExpand = canToggleTodoChildren(item, children, childView);
    const canDoubleExpand = canExpand && editingId !== item.id;
    const expanded = expandedParents.includes(item.id) || groupExpanded;
    const expandLabel = expanded ? "折叠子项" : "展开子项";
    return (
      <li
        key={item.id}
        className={"todo-row" + (item.done ? " done" : "")}
        onMouseDown={
          canDoubleExpand
            ? (e) => {
                // Chromium starts word selection on the second mousedown,
                // before dblclick fires; cancel only that second press.
                if (e.detail > 1 && isTodoRowDoubleClickTarget(e.target))
                  e.preventDefault();
              }
            : undefined
        }
        onDoubleClick={
          canDoubleExpand
            ? (e) => {
                if (!isTodoRowDoubleClickTarget(e.target)) return;
                e.preventDefault();
                toggleParent(item.id);
              }
            : undefined
        }
      >
        {canExpand && (
          <button
            type="button"
            className="todo-expand"
            aria-label={expandLabel}
            title={expandLabel}
            aria-expanded={expanded}
            disabled={busy}
            onClick={() => toggleParent(item.id)}
          >
            {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          </button>
        )}
        <button
          type="button"
          className="todo-check"
          aria-pressed={item.done}
          aria-label={item.done ? "标记为未完成" : "标记为已完成"}
          disabled={busy}
          onClick={() => toggle(item)}
        >
          {item.done && <Check size={13} />}
        </button>
        {editingId === item.id ? (
          <form
            className="todo-edit"
            onSubmit={(e) => {
              e.preventDefault();
              saveEdit(item);
            }}
          >
            <input
              autoFocus
              aria-label="编辑待办内容"
              maxLength={TODO_TITLE_MAX}
              value={editDraft}
              onChange={(e) => setEditDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setEditingId(null);
              }}
            />
            <button type="submit" aria-label="保存标题" disabled={busy}>
              <Check size={13} />
            </button>
            <button
              type="button"
              aria-label="取消修改"
              onClick={() => setEditingId(null)}
            >
              <X size={13} />
            </button>
          </form>
        ) : (
          <div className="todo-body">
            <b>{item.title}</b>
            <small>
              {item.due_date && (
                <span className={"todo-due " + state}>
                  {formatDueLabel(item)}
                </span>
              )}
              {children.length > 0 && (
                <span className="todo-child-count">
                  {children.filter((child) => child.done).length}/{children.length}
                  {childView.mode === "hidden" && " · 已隐藏"}
                </span>
              )}
              {item.tags.map((tag) => (
                <span key={tag} className="todo-tag">
                  {tag}
                </span>
              ))}
            </small>
          </div>
        )}
        {children.length > 0 && editingId !== item.id && (
          <span className="todo-mini-bar" aria-hidden="true">
            <i style={{ width: `${ratio * 100}%` }} />
          </span>
        )}
        {item.priority > 0 && (
          <span className={"todo-priority-dot p" + item.priority} />
        )}
        {editingId !== item.id && (
          <>
            {/* With progress notes this button is the shortcut to the 进展
                tab, so its label says what it carries instead of "详情". */}
            {item.progress.length > 0 && (
              <button
                type="button"
                className="todo-open"
                aria-label={`查看 ${item.progress.length} 条进展`}
                onClick={() => openDetail(item.id, "progress")}
              >
                {item.progress.length} 条进展
              </button>
            )}
            {rowActions(item)}
          </>
        )}
      </li>
    );
  };

  const searched = filterTodos(items, query);
  const visible = useMemo(() => {
    const today = todayKeyOf(new Date());
    switch (smartView) {
      case "today":
        return searched.filter((i) => i.due_date === today);
      case "important":
        return searched.filter((i) => i.priority >= 3);
      case "planned":
        return searched.filter((i) => Boolean(i.due_date));
      case "completed":
        return searched.filter((i) => i.done);
      default:
        return searched;
    }
  }, [searched, smartView]);
  const ordered = useMemo(() => {
    const copy = [...visible];
    if (sortBy === "date") {
      copy.sort((a, b) => (a.due_date ?? "9999").localeCompare(b.due_date ?? "9999") || (a.due_time ?? "").localeCompare(b.due_time ?? ""));
    } else if (sortBy === "priority") {
      copy.sort((a, b) => b.priority - a.priority);
    } else if (sortBy === "title") {
      copy.sort((a, b) => a.title.localeCompare(b.title, "zh-CN"));
    }
    return copy;
  }, [visible, sortBy]);
  const groups = splitTodos(ordered);
  const allTree = buildTodoTree(ordered);
  // A group belongs to the active section when its top-level parent is open.
  // Finished children stay under that parent (struck through) instead of being
  // moved into the archive section.
  const tree = allTree.filter(({ parent }) => !parent.done);
  const doneTree = allTree.filter(({ parent }) => parent.done);

  return (
    <>
      <div className="settings-tabs todo-tabs" role="tablist" aria-label="待办分组">
        {TABS.map((entry) => (
          <button
            key={entry.key}
            type="button"
            role="tab"
            aria-selected={tab === entry.key}
            className={tab === entry.key ? "selected" : ""}
            onClick={() => setTab(entry.key)}
          >
            <entry.icon size={14} />
            {entry.label}
          </button>
        ))}
      </div>

      {!service.desktop && (
        <div className="demo-banner">
          <ListTodo size={15} />
          <span>
            <b>演示预览</b> · 待办只在桌面端的本机文件里保存，浏览器预览不读写它。
          </span>
        </div>
      )}

      {error && (
        <div className="error-banner" role="alert">
          <span>{error}</span>
          <button type="button" onClick={() => setError("")}>
            知道了
          </button>
        </div>
      )}

      {loading ? (
        <div className="loading-state">
          <LoaderCircle size={20} className="spinning" />
          <p>正在读取待办…</p>
        </div>
      ) : tab === "workbench" ? (
        <TodoWorkbench
          items={items}
          onOpen={(item) => openDetail(item.id)}
        />
      ) : tab === "calendar" ? (
        <TodoCalendar
          items={items}
          onOpen={(item) => openDetail(item.id)}
          onMove={(item, day) => void run(() => service.updateTodo(item.id, { due_date: day }))}
        />
      ) : tab === "quadrants" ? (
        <TodoQuadrants items={items} onOpen={(item) => openDetail(item.id)} />
      ) : (
        <Panel
          className="todo-list-tab"
          title="全部待办"
          eyebrow="ALL TASKS"
          action={
            <div className="ranking-tools">
              <span className="panel-tag">{stats.active} 项待办</span>
              <DropdownSelect
                ariaLabel="子项显示方式"
                value={childViewValue}
                options={childViewOptions}
                onChange={changeChildView}
              />
              <label className="search-box">
                <Search size={13} aria-hidden="true" />
                <input
                  aria-label="搜索待办"
                  placeholder="搜索标题 / 备注 / 标签"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </label>
            </div>
          }
        >
          <div className="todo-list-toolbar">
            <div className="todo-smart-views" role="group" aria-label="智能视图">
              {(["all", "today", "important", "planned", "completed"] as const).map((view) => (
                <button
                  key={view}
                  type="button"
                  className={smartView === view ? "selected" : ""}
                  aria-pressed={smartView === view}
                  onClick={() => setSmartView(view)}
                >
                  {{ all: "全部", today: "今天", important: "重要", planned: "计划", completed: "已完成" }[view]}
                </button>
              ))}
            </div>
            <DropdownSelect
              ariaLabel="排序方式"
              value={sortBy}
              options={[
                { value: "smart", label: "智能排序" },
                { value: "date", label: "按日期" },
                { value: "priority", label: "按优先级" },
                { value: "title", label: "按标题" },
              ]}
              onChange={(next: string) => setSortBy(next as typeof sortBy)}
            />
          </div>

          <form
            className="todo-compose"
            onSubmit={(e) => {
              e.preventDefault();
              add();
            }}
          >
            <input
              aria-label="新增待办"
              placeholder="要做什么？回车添加"
              maxLength={TODO_TITLE_MAX}
              value={draft}
              disabled={!service.desktop && !service.todosDemo}
              onChange={(e) => {
                setDraft(e.target.value);
                if (error) setError("");
              }}
            />
            <button
              type="submit"
              className="primary-button"
              disabled={(!service.desktop && !service.todosDemo) || busy || !draft.trim()}
            >
              <Plus size={14} />
              添加
            </button>
          </form>

          {items.length === 0 ? (
            <Empty
              text="还没有待办"
              detail="写下第一件事，它会保存在本机 todos.json，不联网、不上传。"
            />
          ) : visible.length === 0 ? (
            <Empty
              text="没有匹配的待办"
              detail={`没有内容包含「${query.trim()}」`}
            />
          ) : (
            <>
              {tree.length > 0 && (
                <ul className="todo-list">
                  {tree.map(({ parent, children }) => {
                    const groupExpanded = expandedParents.includes(parent.id);
                    const shown = visibleTodoChildren(
                      children,
                      childView,
                      groupExpanded,
                    );
                    return (
                      <div key={parent.id} className="todo-group">
                        {listRow(parent, children, groupExpanded)}
                        {shown.length > 0 && (
                          <ul className="todo-list todo-children">
                            {shown.map((kid) => listRow(kid, []))}
                            {!groupExpanded &&
                              shown.length < children.length && (
                                <li className="todo-more-children">
                                  <button
                                    type="button"
                                    className="text-button"
                                    disabled={busy}
                                    onClick={() => toggleParent(parent.id)}
                                  >
                                    展开其余 {children.length - shown.length} 个子项
                                  </button>
                                  <button
                                    type="button"
                                    className="text-button"
                                    disabled={busy}
                                    onClick={() => openDetail(parent.id, "subs")}
                                  >
                                    在详情中查看
                                  </button>
                                </li>
                              )}
                          </ul>
                        )}
                      </div>
                    );
                  })}
                </ul>
              )}
              {doneTree.length > 0 && (
                <>
                  <div className="todo-section-head">
                    <span>已完成 {groups.done.length}</span>
                    <button
                      type="button"
                      className="text-button"
                      disabled={busy}
                      onClick={() => void run(() => service.clearDoneTodos())}
                    >
                      <Trash2 size={13} />
                      清空已完成
                    </button>
                  </div>
                  <ul className="todo-list">
                    {/* The done section is an archive, not a work queue: show only
                        finished top-level rows. Their children stay attached to the
                        parent in the detail view and are cleared with it. */}
                    {doneTree.map(({ parent, children }) => (
                      <div key={parent.id} className="todo-done-row">
                        {listRow(parent, [])}
                        {children.length > 0 && (
                          <span className="todo-done-children" title={`该待办含 ${children.length} 个子项`}>
                            {children.length} 个子项
                          </span>
                        )}
                      </div>
                    ))}
                  </ul>
                </>
              )}
            </>
          )}

          {deleteId && (
            <TodoDeleteDialog
              title="删除待办？"
              message="该待办含有子项，删除会同时删除所有子项，且不可恢复。"
              onCancel={() => setDeleteId(null)}
              onConfirm={() => {
                const target = byId.get(deleteId);
                if (target) deleteItem(target);
              }}
            />
          )}

          <Note>
            待办只存本机 <code>todos.json</code>
            ，不进入键鼠统计与备份文件；只记录你写的文字，绝不读取输入内容。
          </Note>
        </Panel>
      )}

      {detail && createPortal(
        <div
          className="todo-detail-overlay"
          role="dialog"
          aria-modal="true"
          aria-label="待办详情"
          onClick={(e) => {
            if (e.target === e.currentTarget) setDetailId(null);
          }}
        >
          {/* data-popup-host: DateField positions its calendar in this
              element's coordinate space, not the window's. */}
          <div className="todo-detail-panel" data-popup-host>
            <TodoDetail
              key={detail.id}
              item={detail}
              initialTab={detailTab}
              onDelete={deleteItem}
              parent={
                detail.parent_id
                  ? (byId.get(detail.parent_id) ?? null)
                  : null
              }
              children={items.filter((i) => i.parent_id === detail.id)}
              onClose={() => setDetailId(null)}
              onChanged={reload}
              onOpenParent={(next) => openDetail(next.id)}
              onOpenChild={(next) => openDetail(next.id, "detail")}
              onNavigate={(delta) => {
                const ids = ordered.filter((i) => !i.parent_id).map((i) => i.id);
                const at = ids.indexOf(detail.id);
                const target = ids[at + delta];
                if (target) openDetail(target);
              }}
              canNavigatePrev={ordered.filter((i) => !i.parent_id).findIndex((i) => i.id === detail.id) > 0}
              canNavigateNext={ordered.filter((i) => !i.parent_id).findIndex((i) => i.id === detail.id) < ordered.filter((i) => !i.parent_id).length - 1}
            />
          </div>
        </div>,
        document.body
      )}
    </>
  );
}
