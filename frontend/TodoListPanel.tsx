import type { Dispatch, RefObject, SetStateAction } from "react";
import {
  Archive,
  ClipboardCheck,
  Filter,
  LoaderCircle,
  Pencil,
  Plus,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { Empty, Panel, DropdownSelect } from "./components";
import type { TodoItem, TodoSummary } from "./types";
import {
  filterDescription,
  type TodoSavedFilter,
  type TodoSavedFilterView,
} from "./savedFilters";
import type { TodoListModel } from "./useTodoListModel";
import type { TodoChildViewControls } from "./useTodoChildView";
import type { TodoListDragControls } from "./useTodoListDrag";
import type { TodoRowActions } from "./useTodoRowActions";
import type {
  TodoDetailTab,
  TodoDialog,
  TodoSmartView,
  TodoSortBy,
} from "./TodoPage";
import { TodoListTree } from "./TodoListTree";
import { listEmptyCopy } from "./todoListEmpty";

export interface TodoListPanelProps {
  /** Derived rows, counts and empty-state copy from useTodoListModel. */
  model: TodoListModel;
  /** Saved-filter view state from useTodoFilters. */
  filters: {
    savedFilters: TodoSavedFilter[];
    filterView: TodoSavedFilterView;
    selectFilterView: (next: TodoSavedFilterView) => void;
    openFilterEditor: (saved?: TodoSavedFilter) => void;
  };
  /** Smart-view, sort and search controls. */
  view: {
    smartView: TodoSmartView;
    setSmartView: (view: TodoSmartView) => void;
    sortBy: TodoSortBy;
    setSortBy: (sortBy: TodoSortBy) => void;
    query: string;
    setQuery: (query: string) => void;
    searchRef: RefObject<HTMLInputElement | null>;
  };
  /** Child visibility preference and expanded parents. */
  childView: TodoChildViewControls;
  /** Completed view load state and the archive-completed action. */
  completed: {
    error: string;
    loading: boolean;
    reload: () => Promise<boolean>;
    archiveCompleted: () => Promise<void>;
  };
  /** Row editing state, write callbacks and the per-row action renderer. */
  rows: TodoRowActions;
  /** Drag state, list ref and drop callbacks from useTodoListDrag. */
  drag: TodoListDragControls;
  busy: boolean;
  now: Date;
  summary: TodoSummary | null;
  myDaySelectedIds: Set<string>;
  openCreate: () => void;
  openDetail: (id: string, tab?: TodoDetailTab, seed?: TodoItem) => void;
  setDialog: Dispatch<SetStateAction<TodoDialog | null>>;
}

/**
 * The list tab: toolbar (saved filters, child view, search, smart views, sort,
 * create), completed-view states, the nested tree and the drag status line.
 */
export function TodoListPanel({
  model,
  filters,
  view,
  childView,
  completed,
  rows,
  drag,
  busy,
  now,
  summary,
  myDaySelectedIds,
  openCreate,
  openDetail,
  setDialog,
}: TodoListPanelProps) {
  const {
    stats,
    listSource,
    completedView,
    completedViewState,
    activeFilter,
    visible,
    tree,
    nestedRoots,
    completedCount,
    hiddenSummary,
  } = model;
  const { savedFilters, filterView, selectFilterView, openFilterEditor } =
    filters;
  const {
    smartView,
    setSmartView,
    sortBy,
    setSortBy,
    query,
    setQuery,
    searchRef,
  } = view;
  const {
    childView: childViewMode,
    childViewOptions,
    childViewValue,
    changeChildView,
    expandedParents,
    toggleParent,
  } = childView;
  const {
    error: completedError,
    loading: completedLoading,
    reload: loadCompleted,
    archiveCompleted,
  } = completed;
  const {
    editingId,
    setEditingId,
    editDraft,
    setEditDraft,
    saveEdit,
    toggle,
    rowActions,
  } = rows;
  const { todoDragUi, reorderStatus, listRef, rowPointerDown } = drag;
  const emptyCopy = listEmptyCopy({
    completedView,
    query,
    hasFilter: Boolean(activeFilter),
    smartView,
    filterName: activeFilter?.name,
  });
  return (
    <Panel
      className="todo-list-tab"
      title={completedView ? "已完成" : "全部待办"}
      eyebrow={completedView ? "COMPLETED" : "ALL TASKS"}
      hint="待办只存本机 todos.json，不进入键鼠统计与备份文件；只记录你写的文字，绝不读取输入内容。"
      action={
        <div className="ranking-tools">
          <span className="panel-tag">
            {completedView
              ? `${completedCount} 项已完成`
              : `${stats.active} 项待办`}
          </span>
          <button
            type="button"
            className="secondary-button todo-review-open"
            aria-label="开始周回顾"
            data-tip="快捷键：R"
            onClick={() => setDialog({ kind: "review" })}
          >
            <ClipboardCheck size={13} aria-hidden="true" />
            周回顾
          </button>
          <DropdownSelect
            ariaLabel="保存的筛选"
            value={filterView.type === "saved" ? filterView.id : "all"}
            options={[
              { value: "all", label: "不限筛选" },
              ...savedFilters.map((entry) => ({
                value: entry.id,
                label: entry.name,
              })),
            ]}
            onChange={(value) =>
              selectFilterView(
                value === "all"
                  ? { type: "all" }
                  : { type: "saved", id: value },
              )
            }
          />
          <button
            type="button"
            className="secondary-button todo-filter-edit"
            aria-label="新建保存筛选"
            onClick={() => openFilterEditor()}
          >
            <Filter size={13} aria-hidden="true" />
            新筛选
          </button>
          <DropdownSelect
            ariaLabel="子项显示方式"
            value={childViewValue}
            options={childViewOptions}
            onChange={changeChildView}
          />
          <label className="search-box">
            <Search size={13} aria-hidden="true" />
            <input
              ref={searchRef}
              aria-label="搜索待办"
              data-tip="快捷键：/"
              placeholder="搜索标题 / 备注 / 标签"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
        </div>
      }
    >
      {activeFilter && (
        <div className="todo-filter-active" role="status">
          <span>
            正在使用「{activeFilter.name}」：
            {filterDescription(activeFilter)}
          </span>
          <button
            type="button"
            className="icon-button"
            aria-label="编辑当前筛选"
            data-tip="编辑当前筛选"
            onClick={() => openFilterEditor(activeFilter)}
          >
            <Pencil size={13} />
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="清除当前筛选"
            data-tip="清除当前筛选"
            onClick={() => selectFilterView({ type: "all" })}
          >
            <X size={13} />
          </button>
        </div>
      )}

      <div className="todo-list-toolbar">
        <div className="todo-smart-views-row">
          <div className="todo-smart-views" role="group" aria-label="智能视图">
            {(
              ["all", "today", "important", "planned", "completed"] as const
            ).map((entry) => (
              <button
                key={entry}
                type="button"
                className={smartView === entry ? "selected" : ""}
                aria-pressed={smartView === entry}
                onClick={() => setSmartView(entry)}
              >
                {
                  {
                    all: "全部",
                    today: "今天",
                    important: "重要",
                    planned: "计划",
                    completed: "已完成",
                  }[entry]
                }
              </button>
            ))}
          </div>
          <button
            type="button"
            className="secondary-button todo-archive-completed"
            aria-label="归档已完成待办"
            data-tip={
              completedCount > 0 ? "把已完成的待办移入归档" : "没有已完成的待办"
            }
            disabled={busy || completedCount === 0}
            onClick={() => void archiveCompleted()}
          >
            <Archive size={13} aria-hidden="true" />
            归档
          </button>
        </div>
        <div className="todo-list-toolbar-actions">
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
          <button
            type="button"
            className="primary-button todo-create-open"
            aria-label="新增待办"
            data-tip="快捷键：A"
            onClick={openCreate}
          >
            <Plus size={14} aria-hidden="true" />
            新增
          </button>
        </div>
      </div>

      {completedView && completedCount > 0 && (
        <div className="todo-section-head">
          <span>已完成 {completedCount}</span>
          <button
            type="button"
            className="text-button"
            disabled={busy}
            onClick={() => setDialog({ kind: "clear-done" })}
          >
            <Trash2 size={13} aria-hidden="true" />
            清空已完成
          </button>
        </div>
      )}

      {completedView && completedViewState === "error" ? (
        <div className="error-banner" role="alert">
          <span>{completedError}</span>
          <button
            type="button"
            disabled={completedLoading}
            onClick={() => void loadCompleted()}
          >
            重试
          </button>
        </div>
      ) : completedView && completedViewState === "loading" ? (
        <div className="loading-state">
          <LoaderCircle size={20} className="spinning" />
          <p>正在读取已完成…</p>
        </div>
      ) : listSource.length === 0 ? (
        <Empty
          text={completedView ? "还没有已完成待办" : "还没有待办"}
          detail={
            completedView
              ? "在清单里勾选完成后会出现在这里；点击上方「归档」可把已完成的待办移入归档。"
              : hiddenSummary
                ? `${hiddenSummary}；这里只显示进行中的待办。`
                : "点击上方「新增」写下第一件事，它会保存在本机 todos.json，不联网、不上传。"
          }
        />
      ) : visible.length === 0 ? (
        <Empty text={emptyCopy.text} detail={emptyCopy.detail} />
      ) : (
        <TodoListTree
          tree={tree}
          nestedRoots={nestedRoots}
          summary={summary}
          now={now}
          myDaySelectedIds={myDaySelectedIds}
          childView={childViewMode}
          editingId={editingId}
          editDraft={editDraft}
          expandedParents={expandedParents}
          busy={busy}
          completedView={completedView}
          todoDragUi={todoDragUi}
          listRef={listRef}
          rowPointerDown={rowPointerDown}
          toggleParent={toggleParent}
          toggle={toggle}
          saveEdit={saveEdit}
          setEditDraft={setEditDraft}
          setEditingId={setEditingId}
          openDetail={openDetail}
          rowActions={rowActions}
        />
      )}
      <p className="todo-reorder-status" role="status" aria-live="polite">
        {reorderStatus}
      </p>
    </Panel>
  );
}
