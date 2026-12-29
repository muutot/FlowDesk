import type { ReactNode, RefObject } from "react";
import type { TodoItem, TodoSummary } from "./types";
import { TodoListRow, type TodoListRowProps } from "./TodoListRow";
import {
  canToggleTodoChildren,
  dueState,
  formatDueLabel,
  visibleTodoChildren,
  type TodoChildView,
  type TodoNode,
  type TodoTree,
} from "./todos";
import type { TodoDetailTab } from "./TodoPage";
import type { TodoListDrag } from "./useTodoListDrag";

/**
 * Nested list rows for the list tab. Every level follows the same childView /
 * expandedParents preview rules and renders the same memoized TodoListRow.
 */
export function TodoListTree({
  tree,
  nestedRoots,
  summary,
  now,
  myDaySelectedIds,
  childView,
  editingId,
  editDraft,
  expandedParents,
  busy,
  completedView,
  todoDragUi,
  listRef,
  rowPointerDown,
  toggleParent,
  toggle,
  saveEdit,
  setEditDraft,
  setEditingId,
  openDetail,
  rowActions,
}: {
  tree: TodoTree[];
  nestedRoots: Map<string, TodoNode>;
  summary: TodoSummary | null;
  now: Date;
  myDaySelectedIds: Set<string>;
  childView: TodoChildView;
  editingId: string | null;
  editDraft: string;
  expandedParents: string[];
  busy: boolean;
  completedView: boolean;
  todoDragUi: TodoListDrag | null;
  listRef: RefObject<HTMLUListElement | null>;
  rowPointerDown: TodoListRowProps["onRowPointerDown"];
  toggleParent: (id: string) => void;
  toggle: (item: TodoItem) => void;
  saveEdit: (item: TodoItem) => void;
  setEditDraft: (value: string) => void;
  setEditingId: (id: string | null) => void;
  openDetail: (id: string, tab?: TodoDetailTab, seed?: TodoItem) => void;
  rowActions: (item: TodoItem, inMyDay: boolean) => ReactNode;
}) {
  const listRow = (
    item: TodoItem,
    children: TodoItem[],
    groupExpanded = false,
  ) => {
    // Finished children live in the completed view or archive and are not
    // loaded here; the summary still gives the true done/total ratio.
    const childStat = summary?.children[item.id];
    const childTotal = childStat ? childStat.total : children.length;
    const childDone = childStat
      ? childStat.done
      : children.filter((child) => child.done).length;
    const ratio = childTotal > 0 ? childDone / childTotal : 0;
    const state = dueState(item, now);
    const inMyDay = myDaySelectedIds.has(item.id);
    const canExpand = canToggleTodoChildren(item, children, childView);
    const editing = editingId === item.id;
    const canDoubleExpand = canExpand && !editing;
    const expanded = expandedParents.includes(item.id) || groupExpanded;
    const expandLabel = expanded ? "折叠子项" : "展开子项";
    return (
      <TodoListRow
        key={item.id}
        item={item}
        childTotal={childTotal}
        childDone={childDone}
        ratio={ratio}
        due={state}
        dueLabel={item.due_date ? formatDueLabel(item, now) : ""}
        inMyDay={inMyDay}
        canExpand={canExpand}
        canDoubleExpand={canDoubleExpand}
        expanded={expanded}
        expandLabel={expandLabel}
        editing={editing}
        editDraft={editing ? editDraft : ""}
        busy={busy}
        childViewHidden={childView.mode === "hidden"}
        draggable={!completedView && editingId !== item.id}
        dragDrop={
          todoDragUi?.active
            ? todoDragUi.targetId === item.id
              ? "child"
              : todoDragUi.insertId === item.id
                ? todoDragUi.insertAfter
                  ? "after"
                  : "before"
                : undefined
            : undefined
        }
        dragging={Boolean(
          todoDragUi?.active && todoDragUi.draggedId === item.id,
        )}
        dropLabel={
          Boolean(todoDragUi?.active) && todoDragUi?.targetId === item.id
        }
        onRowPointerDown={rowPointerDown}
        toggleParent={toggleParent}
        toggle={toggle}
        saveEdit={saveEdit}
        setEditDraft={setEditDraft}
        setEditingId={setEditingId}
        openDetail={openDetail}
        rowActions={rowActions}
      />
    );
  };

  // One branch of the nested list: the row plus, when visible, its own children
  // through the same childView / expandedParents rules at every level.
  const renderNodeChildren = (node: TodoNode) => {
    const expanded = expandedParents.includes(node.item.id);
    const shown = visibleTodoChildren(node.children, childView, expanded);
    if (shown.length === 0) return null;
    return (
      <ul className="todo-list todo-children">
        {shown.map((childNode) => renderNodeBranch(childNode))}
        {!expanded && shown.length < node.children.length && (
          <li className="todo-more-children">
            <button
              type="button"
              className="text-button"
              disabled={busy}
              onClick={() => toggleParent(node.item.id)}
            >
              展开其余 {node.children.length - shown.length} 个子项
            </button>
            <button
              type="button"
              className="text-button"
              disabled={busy}
              onClick={() => openDetail(node.item.id, "subs")}
            >
              在详情中查看
            </button>
          </li>
        )}
      </ul>
    );
  };

  const renderNodeBranch = (node: TodoNode) => {
    const children = node.children.map((child) => child.item);
    return (
      <div key={node.item.id} className="todo-group">
        {listRow(node.item, children, expandedParents.includes(node.item.id))}
        {renderNodeChildren(node)}
      </div>
    );
  };

  return (
    <ul
      className={"todo-list" + (todoDragUi ? " todo-list-dragging" : "")}
      ref={listRef}
    >
      {tree.map(({ parent, children }) => {
        const groupExpanded = expandedParents.includes(parent.id);
        const rootNode = nestedRoots.get(parent.id);
        return (
          <div key={parent.id} className="todo-group">
            {listRow(parent, children, groupExpanded)}
            {rootNode && renderNodeChildren(rootNode)}
          </div>
        );
      })}
    </ul>
  );
}
