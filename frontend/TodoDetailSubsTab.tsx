import type {
  PointerEvent as ReactPointerEvent,
  RefObject,
} from "react";
import {
  Check,
  GripVertical,
  Pencil,
  Plus,
  Trash2,
} from "lucide-react";
import type { TodoItem } from "./types";
import {
  TODO_DEPTH_ERROR,
  TODO_MAX_DEPTH,
  TODO_TITLE_MAX,
  TODO_TOO_MANY_CHILDREN_ERROR,
  type TodoNode,
} from "./todos";
import { TODO_FINISHED_SUB_ERROR } from "./useTodoDetailSubs";

export function TodoDetailSubsTab({
  item,
  itemDepth,
  stats,
  rootChildren,
  orderedNodes,
  listRef,
  hiddenChildCount,
  childrenLoading,
  busy,
  childrenComplete,
  subDraft,
  setSubDraft,
  subTargetId,
  subTargetNode,
  subTargetTitle,
  subParentFinished,
  subParentCanAdd,
  subTargetFull,
  subTargetAcceptsChildren,
  subInputRef,
  onAddSub: addSub,
  onCancelSubTarget: setSubTargetId,
  editingChildId,
  childEditDraft,
  setChildEditDraft,
  onStartChildEdit: startChildEdit,
  onSaveChildEdit: saveChildEdit,
  onCancelChildEdit: setEditingChildId,
  onOpenChild,
  onDelete,
  dropTargetId,
  onDragHandlePointerDown,
  dragDisabledFor,
  onSelectSubTarget: startSubTarget,
  onToggleChild,
}: {
  item: TodoItem;
  itemDepth: number;
  stats: { total: number; done: number };
  rootChildren: TodoNode[];
  orderedNodes: (nodes: TodoNode[], parentId: string) => TodoNode[];
  listRef: RefObject<HTMLUListElement | null>;
  hiddenChildCount: number;
  childrenLoading: boolean;
  busy: boolean;
  childrenComplete: boolean;
  subDraft: string;
  setSubDraft: (value: string) => void;
  subTargetId: string | null;
  subTargetNode: TodoNode | null;
  subTargetTitle: string | null;
  subParentFinished: boolean;
  subParentCanAdd: boolean;
  subTargetFull: boolean;
  subTargetAcceptsChildren: boolean;
  subInputRef: RefObject<HTMLInputElement | null>;
  onAddSub: () => void;
  onCancelSubTarget: (id: null) => void;
  editingChildId: string | null;
  childEditDraft: string;
  setChildEditDraft: (value: string) => void;
  onStartChildEdit: (child: TodoItem) => void;
  onSaveChildEdit: (child: TodoItem) => void;
  onCancelChildEdit: (id: null) => void;
  onOpenChild: (child: TodoItem) => void;
  onDelete: (item: TodoItem) => void;
  dropTargetId: string | null;
  onDragHandlePointerDown: (
    event: ReactPointerEvent<HTMLButtonElement>,
    childId: string,
  ) => void;
  dragDisabledFor: (siblingCount: number) => boolean;
  onSelectSubTarget: (child: TodoItem) => void;
  onToggleChild: (child: TodoItem) => void;
}) {
  // One row of the direct-children list. A child that has sub-items of its own
  // shows their count and opens into its own detail instead of expanding here.
  const renderChildBranch = (
    childNode: TodoNode,
    parentId: string,
    siblingCount: number,
  ) => {
    const child = childNode.item;
    const childChildren = childNode.children;
    const childDone = childChildren.filter((entry) => entry.item.done).length;
    // Finished children are shown for review; they cannot take new sub-items.
    const childFinished = child.done || child.archived;
    const canAddBelow = childNode.depth < TODO_MAX_DEPTH && !childFinished;
    // Reordering needs every sibling id; until the summary confirms the loaded
    // children are the full sibling set a partial or stale order would be
    // rejected by the store.
    const dragDisabled = dragDisabledFor(siblingCount);
    return (
      <div key={child.id} className="todo-detail-branch">
        <li
          data-todo-id={child.id}
          data-todo-parent={parentId}
          data-window-drag-block
          className={
            "todo-row" +
            (child.done ? " done" : "") +
            (dropTargetId === child.id ? " drop-target" : "")
          }
        >
          <button
            type="button"
            className="todo-drag-handle"
            aria-label="拖动子项排序"
            data-tip={
              childrenComplete
                ? "按住拖动排序"
                : "子项尚未加载完整，暂不能拖动排序"
            }
            data-window-drag-block
            draggable={false}
            disabled={dragDisabled}
            onPointerDown={(e) => onDragHandlePointerDown(e, child.id)}
          >
            <GripVertical size={13} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="todo-check"
            aria-pressed={child.done}
            aria-label={child.done ? "标记为未完成" : "标记为已完成"}
            disabled={busy}
            onClick={() => onToggleChild(child)}
          >
            {child.done && <Check size={12} />}
          </button>
          {editingChildId === child.id ? (
            <form
              className="todo-edit"
              onSubmit={(e) => {
                e.preventDefault();
                saveChildEdit(child);
              }}
            >
              <input
                autoFocus
                aria-label="编辑子项标题"
                maxLength={TODO_TITLE_MAX}
                value={childEditDraft}
                onChange={(e) => setChildEditDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    e.stopPropagation();
                    setEditingChildId(null);
                  }
                }}
              />
              <button type="submit" aria-label="保存子项标题" disabled={busy}>
                <Check size={13} />
              </button>
            </form>
          ) : (
            <div
              className="todo-body"
              role="button"
              tabIndex={0}
              data-tip="打开子项详情"
              onClick={() => onOpenChild(child)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onOpenChild(child);
                }
              }}
            >
              <b>{child.title}</b>
              {childChildren.length > 0 && (
                <small>
                  <span className="todo-child-count">
                    {childDone}/{childChildren.length} 子项
                  </span>
                </small>
              )}
            </div>
          )}
          <div className="todo-actions">
            <button
              type="button"
              aria-label="添加子项"
              data-tip={
                childFinished
                  ? "已完成或已归档的子项不能添加下级子项"
                  : canAddBelow
                    ? "在这个子项下添加下级子项"
                    : TODO_DEPTH_ERROR
              }
              disabled={busy || !canAddBelow}
              onClick={() => {
                startSubTarget(child);
              }}
            >
              <Plus size={12} />
            </button>
            <button
              type="button"
              aria-label="编辑子项"
              data-tip="编辑子项"
              disabled={busy}
              onClick={() => {
                startChildEdit(child);
              }}
            >
              <Pencil size={12} />
            </button>
            <button
              type="button"
              aria-label="删除子项"
              disabled={busy}
              onClick={() => onDelete(child)}
            >
              <Trash2 size={12} />
            </button>
          </div>
        </li>
      </div>
    );
  };

  return (
        <section className="todo-subsection">
          {/* The tab already names the section, so this row carries only the
              status line instead of repeating "子项" as a bold heading. */}
          <div className="todo-tab-meta">
            {stats.total > 0
              ? `${stats.done}/${stats.total} 完成 · ${Math.round((stats.done / stats.total) * 100)}%`
              : itemDepth >= TODO_MAX_DEPTH
                ? `已达最大层级（${TODO_MAX_DEPTH} 层），不能再添加子项`
                : item.done || item.archived
                  ? "已完成或已归档，不能再添加子项"
                  : "拆成可勾选的小步"}
          </div>
          {stats.total > 0 && (
            <div className="todo-subbar" aria-hidden="true">
              <i style={{ width: `${(stats.done / stats.total) * 100}%` }} />
            </div>
          )}
          {hiddenChildCount > 0 && (
            <p className="todo-hint todo-sub-archived-hint">
              {childrenLoading
                ? `正在加载 ${hiddenChildCount} 个已完成或已归档子项…`
                : `另有 ${hiddenChildCount} 个已完成或已归档子项在「已完成」/「归档」中管理，不在这里加载。`}
            </p>
          )}
          {/* The add form sits above the list: new sub-items are inserted at
              the top of their sibling group, so the new row lands right under
              the input instead of at the bottom of a long list. */}
          {subTargetTitle && (
            <div className="todo-sub-target">
              <span>
                添加到「{subTargetTitle}」
                <small>（第 {subTargetNode?.depth ?? itemDepth} 层）</small>
              </span>
              <button
                type="button"
                className="text-button"
                aria-label="取消指定父项"
                disabled={busy}
                onClick={() => setSubTargetId(null)}
              >
                取消
              </button>
            </div>
          )}
          <form
            className="todo-compose"
            onSubmit={(e) => {
              e.preventDefault();
              addSub();
            }}
          >
            <input
              ref={subInputRef}
              aria-label="新增子项"
              placeholder={
                subParentFinished
                  ? TODO_FINISHED_SUB_ERROR
                  : subTargetFull
                    ? TODO_TOO_MANY_CHILDREN_ERROR
                    : subParentCanAdd
                      ? subTargetTitle
                        ? `添加到「${subTargetTitle}」，回车添加`
                        : "新增子项，回车添加"
                      : `已达最大层级（${TODO_MAX_DEPTH} 层）`
              }
              disabled={!subTargetAcceptsChildren}
              value={subDraft}
              onChange={(e) => setSubDraft(e.target.value)}
            />
            <button
              type="submit"
              className="secondary-button"
              disabled={
                busy || !subDraft.trim() || !subTargetAcceptsChildren
              }
            >
              <Plus size={13} />
              {subTargetTitle ? "下级子项" : "子项"}
            </button>
          </form>
          <ul className="todo-list" ref={listRef}>
            {orderedNodes(rootChildren, item.id).map((childNode) =>
              renderChildBranch(childNode, item.id, rootChildren.length),
            )}
          </ul>
        </section>
  );
}
