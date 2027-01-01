import type { Dispatch, RefObject, SetStateAction } from "react";
import * as service from "./service";
import type { TodoItem } from "./types";
import { TodoReviewDialog } from "./TodoReviewDialog";
import { TodoFilterDialog } from "./TodoFilterDialog";
import { TodoCreateDialog } from "./TodoCreateDialog";
import { TodoDeleteDialog } from "./TodoDeleteDialog";
import type { TodoDialog } from "./TodoPage";
import type { TodoFilters } from "./useTodoFilters";
import type { TodoCreateDialogControls } from "./useTodoCreateDialog";
import type { WeeklyReviewDialogControls } from "./useWeeklyReviewDialog";

export interface TodoPageDialogsProps {
  dialog: TodoDialog | null;
  setDialog: Dispatch<SetStateAction<TodoDialog | null>>;
  busy: boolean;
  run: (fn: () => Promise<unknown>) => Promise<boolean>;
  completedCount: number;
  archivedCount: number;
  /** Todo awaiting delete confirmation because it has children. */
  pendingDelete: TodoItem | null;
  deleteItem: (item: TodoItem) => void;
  byId: Map<string, TodoItem>;
  composeRef: RefObject<HTMLInputElement | null>;
  filterNameRef: RefObject<HTMLInputElement | null>;
  createDialog: TodoCreateDialogControls;
  reviewDialog: WeeklyReviewDialogControls;
  filters: TodoFilters;
}

/**
 * Global dialogs live at the TodoPage root instead of inside a tab branch so
 * opening them never depends on which tab is active. Using one discriminated
 * union also prevents two dialogs from being open (or stuck) at the same time.
 */
export function TodoPageDialogs({
  dialog,
  setDialog,
  busy,
  run,
  completedCount,
  archivedCount,
  pendingDelete,
  deleteItem,
  byId,
  composeRef,
  filterNameRef,
  createDialog,
  reviewDialog,
  filters,
}: TodoPageDialogsProps) {
  const {
    reviewStep,
    setReviewStep,
    reviewDecisions,
    setReviewDecisions,
    reviewNote,
    setReviewNote,
    reviewChoice,
    setReviewChoice,
    reviewTargetId,
    setReviewTargetId,
    reviewData,
    reviewTargets,
    reviewLoaded,
    reviewPersistState,
    reviewPersistError,
    recordReviewDecision,
  } = reviewDialog;
  const {
    savedFilters,
    filterDraft,
    setFilterDraft,
    filterEditorError,
    storeFilters,
    selectFilterView,
    saveFilter,
  } = filters;
  const {
    draft,
    setDraft,
    cancelledQuickAddTokens,
    setCancelledQuickAddTokens,
    quickAddJoinMyDay,
    setQuickAddJoinMyDay,
    quickAdd,
    quickAddTokens,
    quickAddCanJoinMyDay,
    quickAddHint,
    createError,
    setCreateError,
    openCreate,
    closeCreate,
    add,
  } = createDialog;
  const clearDoneDialog = dialog?.kind === "clear-done" && (
    <TodoDeleteDialog
      title="清空已完成？"
      message={`将删除 ${completedCount} 条已完成的待办（含已完成父项和子项），不会影响已归档的待办。`}
      note={
        service.desktop
          ? "删除前会在本机保存一份快照；之后可在设置 → 备份 → 恢复清单快照中恢复。"
          : "浏览器演示没有本地快照文件，也不会写入本地数据。"
      }
      confirmLabel="确认清空"
      onCancel={() => setDialog(null)}
      onConfirm={() => {
        setDialog(null);
        void run(() => service.clearDoneTodosWithSnapshot());
      }}
    />
  );
  const clearArchivedDialog = dialog?.kind === "clear-archived" && (
    <TodoDeleteDialog
      title="清空归档？"
      message={`将删除 ${archivedCount} 条已归档的待办（含已归档父项和子项）。`}
      note={
        service.desktop
          ? "删除前会在本机保存一份快照；之后可在设置 → 备份 → 恢复清单快照中恢复。"
          : "浏览器演示没有本地快照文件，也不会写入本地数据。"
      }
      confirmLabel="确认清空"
      onCancel={() => setDialog(null)}
      onConfirm={() => {
        setDialog(null);
        void run(() => service.clearArchivedTodosWithSnapshot());
      }}
    />
  );
  return (
    <>
      {dialog?.kind === "review" && (
        <TodoReviewDialog
          step={reviewStep}
          decisions={reviewDecisions}
          note={reviewNote}
          choice={reviewChoice}
          targetId={reviewTargetId}
          data={reviewData}
          targets={reviewTargets}
          byId={byId}
          onStepChange={setReviewStep}
          onDecisionsChange={setReviewDecisions}
          onNoteChange={setReviewNote}
          onChoiceChange={setReviewChoice}
          onTargetChange={setReviewTargetId}
          onRecordDecision={recordReviewDecision}
          persistState={reviewLoaded ? reviewPersistState : "loading"}
          persistError={reviewPersistError}
          onClose={() => setDialog(null)}
          onOpenCreate={openCreate}
        />
      )}

      {dialog?.kind === "filter-editor" && (
        <TodoFilterDialog
          nameRef={filterNameRef}
          savedFilters={savedFilters}
          draft={filterDraft}
          setDraft={setFilterDraft}
          error={filterEditorError}
          onClose={() => setDialog(null)}
          onSave={saveFilter}
          onDelete={() => {
            storeFilters(
              savedFilters.filter((entry) => entry.id !== filterDraft.id),
            );
            selectFilterView({ type: "all" });
            setDialog(null);
          }}
        />
      )}

      {dialog?.kind === "create" && (
        <TodoCreateDialog
          composeRef={composeRef}
          draft={draft}
          setDraft={setDraft}
          cancelledQuickAddTokens={cancelledQuickAddTokens}
          setCancelledQuickAddTokens={setCancelledQuickAddTokens}
          quickAddJoinMyDay={quickAddJoinMyDay}
          setQuickAddJoinMyDay={setQuickAddJoinMyDay}
          quickAdd={quickAdd}
          quickAddTokens={quickAddTokens}
          quickAddCanJoinMyDay={quickAddCanJoinMyDay}
          quickAddHint={quickAddHint}
          createError={createError}
          setCreateError={setCreateError}
          busy={busy}
          onClose={closeCreate}
          onSubmit={add}
        />
      )}

      {clearDoneDialog}
      {clearArchivedDialog}
      {pendingDelete && (
        <TodoDeleteDialog
          title="删除待办？"
          message="该待办含有子项，删除会同时删除所有子项及其下级子项，且不可恢复。"
          onCancel={() => setDialog(null)}
          onConfirm={() => deleteItem(pendingDelete)}
        />
      )}
    </>
  );
}
