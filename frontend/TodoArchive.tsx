import { useMemo, useState } from "react";
import {
  ArchiveRestore,
  Check,
  LoaderCircle,
  PanelRightOpen,
  Search,
  Trash2,
} from "lucide-react";
import type { TodoItem } from "./types";
import { Empty, Panel } from "./components";
import { buildTodoTree, formatTodoTime } from "./todos";
import { resolveListLoadState } from "./todoLoadState";

type TodoArchiveProps = {
  /** Explicitly archived items, loaded only when this view is opened. */
  items: TodoItem[];
  loading: boolean;
  /** Last archive load failure; kept separate from an empty archive. */
  error?: string;
  busy: boolean;
  /** Open items, used to name the parent of an archived child. */
  activeItems: TodoItem[];
  /** Total archived rows from the summary; may be known before items arrive. */
  totalCount: number;
  onOpen: (item: TodoItem) => void;
  onRestore: (item: TodoItem) => void;
  onUnarchive: (item: TodoItem) => void;
  onDelete: (item: TodoItem) => void;
  onClear: () => void;
  onRetry?: () => void;
};

/**
 * Dedicated archive entry for explicitly archived todos. Normal views never
 * load or show these rows; opening this tab fetches them on demand so they can
 * be searched, restored, moved back to completed, deleted or cleared (with the
 * same snapshot as import).
 */
export default function TodoArchive({
  items,
  loading,
  error,
  busy,
  activeItems,
  totalCount,
  onOpen,
  onRestore,
  onUnarchive,
  onDelete,
  onClear,
  onRetry,
}: TodoArchiveProps) {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();
  const ordered = useMemo(() => {
    const matched = needle
      ? items.filter(
          (item) =>
            item.title.toLowerCase().includes(needle) ||
            item.notes.toLowerCase().includes(needle) ||
            item.tags.some((tag) => tag.toLowerCase().includes(needle)),
        )
      : items;
    // Newest finish first for top-level rows; children keep their saved order
    // inside `buildTodoTree`.
    return [...matched].sort((a, b) =>
      (b.done_at ?? "").localeCompare(a.done_at ?? ""),
    );
  }, [items, needle]);
  const tree = useMemo(() => buildTodoTree(ordered), [ordered]);
  const activeById = useMemo(
    () => new Map(activeItems.map((item) => [item.id, item])),
    [activeItems],
  );
  const childCountById = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of items) {
      if (!item.parent_id) continue;
      counts.set(item.parent_id, (counts.get(item.parent_id) ?? 0) + 1);
    }
    return counts;
  }, [items]);
  const viewState = resolveListLoadState({
    loading,
    loaded: !loading,
    error: error ?? "",
    count: items.length,
  });

  return (
    <Panel
      className="todo-archive-tab"
      title="归档"
      eyebrow="ARCHIVE"
      hint="归档待办只在打开归档时读取，不会进入日常清单；移回已完成会放回「已完成」，恢复会重新回到待办清单，清空会先在本机保存快照。"
      action={
        <div className="ranking-tools">
          <span className="panel-tag">{totalCount} 项已归档</span>
          <button
            type="button"
            className="secondary-button todo-archive-clear"
            disabled={busy || totalCount === 0}
            onClick={onClear}
          >
            <Trash2 size={13} aria-hidden="true" />
            清空归档
          </button>
        </div>
      }
    >
      <div className="todo-list-toolbar todo-archive-toolbar">
        <label className="search-box">
          <Search size={13} aria-hidden="true" />
          <input
            aria-label="搜索归档"
            placeholder="搜索标题 / 备注 / 标签"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </label>
      </div>

      {viewState === "loading" ? (
        <div className="loading-state">
          <LoaderCircle size={20} className="spinning" />
          <p>正在读取归档…</p>
        </div>
      ) : viewState === "error" ? (
        <div className="error-banner" role="alert">
          <span>{error}</span>
          {onRetry && (
            <button type="button" onClick={onRetry}>
              重试
            </button>
          )}
        </div>
      ) : viewState === "empty" ? (
        <Empty
          text="归档是空的"
          detail="在「已完成」里点击「归档」后，待办会收进这里；日常清单不显示，也不会在平时加载。"
        />
      ) : ordered.length === 0 ? (
        <Empty
          text="没有匹配的归档"
          detail={`没有内容包含「${query.trim()}」`}
        />
      ) : (
        <ul className="todo-list">
          {tree.map(({ parent, children }) => {
            const childCount = childCountById.get(parent.id) ?? children.length;
            // A root whose parent is not in this filtered tree is either a
            // finished child of an open todo or a row hidden by the search;
            // name the original parent from the full archive in both cases.
            const openParent = parent.parent_id
              ? (activeById.get(parent.parent_id) ??
                items.find((item) => item.id === parent.parent_id) ??
                null)
              : null;
            return (
              <li
                key={parent.id}
                className="todo-row done todo-archive-row"
                data-todo-id={parent.id}
              >
                <button
                  type="button"
                  className="todo-check"
                  aria-pressed={true}
                  aria-label="标记为未完成"
                  data-tip="恢复到待办清单"
                  disabled={busy}
                  onClick={() => onRestore(parent)}
                >
                  <Check size={13} />
                </button>
                <div className="todo-body">
                  <b>{parent.title}</b>
                  <small>
                    <span className="todo-archive-done-at">
                      完成于 {formatTodoTime(parent.done_at) || "—"}
                    </span>
                    {openParent && (
                      <span
                        className="todo-archive-parent"
                        data-tip={`原属于：${openParent.title}`}
                      >
                        属于：{openParent.title}
                      </span>
                    )}
                    {childCount > 0 && (
                      <span className="todo-child-count">
                        {childCount} 个子项
                      </span>
                    )}
                    {parent.tags.map((tag) => (
                      <span key={tag} className="todo-tag">
                        {tag}
                      </span>
                    ))}
                  </small>
                </div>
                {parent.priority > 0 && (
                  <span
                    className={"todo-priority-dot p" + parent.priority}
                    aria-label={`优先级 ${parent.priority}`}
                  />
                )}
                <div className="todo-actions">
                  <button
                    type="button"
                    aria-label="移回已完成"
                    data-tip="取消归档，移回已完成"
                    disabled={busy}
                    onClick={() => onUnarchive(parent)}
                  >
                    <ArchiveRestore size={13} />
                  </button>
                  <button
                    type="button"
                    aria-label="打开详情"
                    disabled={busy}
                    onClick={() => onOpen(parent)}
                  >
                    <PanelRightOpen size={13} />
                  </button>
                  <button
                    type="button"
                    aria-label="删除待办"
                    disabled={busy}
                    onClick={() => onDelete(parent)}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </Panel>
  );
}
