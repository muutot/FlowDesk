import { useMemo, useState } from "react";
import type { TaskSession, TodoItem } from "./types";
import { isImportantTodo } from "./todos";
import {
  weeklyReview,
  type WeeklyReview,
  type WeeklyReviewDecision,
  type WeeklyReviewStep,
} from "./weeklyReview";

export function useWeeklyReviewDialog({
  open,
  items,
  sessions = [],
}: {
  open: boolean;
  items: TodoItem[];
  sessions?: TaskSession[];
}) {
  const [reviewStep, setReviewStep] = useState<WeeklyReviewStep>("inbox");
  const [reviewDecisions, setReviewDecisions] = useState<
    WeeklyReviewDecision[]
  >([]);
  const [reviewNote, setReviewNote] = useState("");
  const [reviewChoice, setReviewChoice] = useState("");
  const [reviewTargetId, setReviewTargetId] = useState<string | null>(null);
  const reviewData = useMemo<WeeklyReview>(
    () =>
      open
        ? weeklyReview(items, new Date(), sessions)
        : {
            start: "",
            end: "",
            completed: [],
            overdue: [],
            stale: [],
            load: { totalMinutes: 0, taskCount: 0, byDay: [] },
          },
    [open, items, sessions],
  );
  const reviewTargets: Record<WeeklyReviewStep, TodoItem[]> = useMemo(() => {
    if (!open)
      return {
        inbox: [],
        overdue: [],
        stale: [],
        load: [],
        next_week: [],
      };
    return {
      inbox: items.filter(
        (item) => !item.parent_id && !item.due_date && !item.done,
      ),
      overdue: reviewData.overdue,
      stale: reviewData.stale,
      load: items.filter((item) => {
        const hasActual = (reviewData.load.actualTodoIds ?? []).includes(
          item.id,
        );
        return (
          hasActual ||
          (item.due_date &&
            item.due_date >= reviewData.start &&
            item.due_date <= reviewData.end &&
            (item.duration_minutes ?? 0) > 0)
        );
      }),
      next_week: items.filter(
        (item) => !item.parent_id && isImportantTodo(item) && !item.done,
      ),
    };
  }, [open, items, reviewData]);
  const recordReviewDecision = () => {
    if (!reviewChoice) return;
    setReviewDecisions((prev) => [
      ...prev,
      {
        id: `${Date.now()}-${prev.length}`,
        at: new Date().toISOString(),
        step: reviewStep,
        targetId: reviewTargetId,
        decision: reviewChoice,
        note: reviewNote.trim(),
      },
    ]);
    setReviewTargetId(null);
    setReviewNote("");
    setReviewChoice("");
  };
  return {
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
    recordReviewDecision,
  };
}

export type WeeklyReviewDialogControls = ReturnType<
  typeof useWeeklyReviewDialog
>;
