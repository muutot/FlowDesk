import { useCallback, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import * as service from "./service";
import {
  formatQuickAddPreview,
  parseQuickAdd,
  quickAddToTodoInput,
  type QuickAddToken,
} from "./quickAdd";
import { canJoinMyDay } from "./todos";
import { toggleMyDaySelection, type MyDayState } from "./myDay";
import type { TodoDialog } from "./TodoPage";

export function useTodoCreateDialog({
  busy,
  setBusy,
  reload,
  storeMyDay,
  setDialog,
}: {
  busy: boolean;
  setBusy: Dispatch<SetStateAction<boolean>>;
  reload: (clearError?: boolean) => Promise<boolean>;
  storeMyDay: (
    update: MyDayState | ((prev: MyDayState) => MyDayState),
  ) => void;
  setDialog: Dispatch<SetStateAction<TodoDialog | null>>;
}) {
  const [draft, setDraft] = useState("");
  const [cancelledQuickAddTokens, setCancelledQuickAddTokens] = useState<
    string[]
  >([]);
  const [quickAddJoinMyDay, setQuickAddJoinMyDay] = useState(false);
  const [createError, setCreateError] = useState("");
  const openCreate = useCallback(() => {
    setCreateError("");
    setDialog({ kind: "create" });
  }, []);
  const closeCreate = useCallback(() => {
    // Mirror TodoMeetings: a save in flight owns the dialog until it settles,
    // otherwise a stale completion would clear or close a reopened dialog.
    if (busy) return;
    setCreateError("");
    setDraft("");
    setCancelledQuickAddTokens([]);
    setQuickAddJoinMyDay(false);
    setDialog(null);
  }, [busy]);
  const quickAdd = useMemo(
    () =>
      cancelledQuickAddTokens.length
        ? parseQuickAdd(draft, new Date(), cancelledQuickAddTokens)
        : parseQuickAdd(draft),
    [draft, cancelledQuickAddTokens],
  );
  const quickAddTokens: QuickAddToken[] = quickAdd.ok ? quickAdd.tokens : [];
  const quickAddCanJoinMyDay = quickAdd.ok && !quickAdd.patch.due_date;
  const quickAddHint =
    draft.trim() && quickAdd.ok
      ? formatQuickAddPreview(quickAdd.preview)
      : "支持“明天 15:00 !高 #工作”“每周一”“每月”等快捷写法";

  const add = () => {
    if (busy) return;
    if (!quickAdd.ok) {
      setCreateError(quickAdd.error);
      return;
    }
    // Clear the box only after the write landed: a failed save keeps the text
    // the user just typed instead of dropping it on the floor.
    if (!quickAddCanJoinMyDay && quickAddJoinMyDay) setQuickAddJoinMyDay(false);
    const joinMyDay = quickAddJoinMyDay && quickAddCanJoinMyDay;
    setBusy(true);
    setCreateError("");
    void service
      .createTodo(quickAddToTodoInput(quickAdd.patch))
      .then((created) => {
        setDraft("");
        setQuickAddJoinMyDay(false);
        setCancelledQuickAddTokens([]);
        setDialog(null);
        return reload().then(() => {
          if (joinMyDay && canJoinMyDay(created))
            storeMyDay((prev) => toggleMyDaySelection(prev, created.id));
        });
      })
      .catch((e) => setCreateError(String(e)))
      .finally(() => setBusy(false));
  };
  return {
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
  };
}

export type TodoCreateDialogControls = ReturnType<typeof useTodoCreateDialog>;
