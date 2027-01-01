import { useEffect, useMemo, useRef, useState } from "react";
import type { TaskSession, TodoItem } from "./types";
import { isImportantTodo } from "./todos";
import * as service from "./service";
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
  const [reviewLoaded, setReviewLoaded] = useState(false);
  const [reviewPersistState, setReviewPersistState] = useState<
    "idle" | "loading" | "saving" | "saved" | "error"
  >("idle");
  const [reviewPersistError, setReviewPersistError] = useState("");
  const reviewSaveChain = useRef<Promise<unknown>>(Promise.resolve());
  const reviewSaveSeq = useRef(0);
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
  const weekStart = reviewData.start;
  useEffect(() => {
    if (!open || !weekStart) return;
    let cancelled = false;
    setReviewLoaded(false);
    setReviewDecisions([]);
    setReviewPersistState("loading");
    setReviewPersistError("");
    service
      .getWeeklyReview(weekStart)
      .then((record) => {
        if (cancelled) return;
        setReviewDecisions(record.decisions);
        setReviewLoaded(true);
        setReviewPersistState("idle");
      })
      .catch((error) => {
        if (cancelled) return;
        setReviewLoaded(true);
        setReviewPersistState("error");
        setReviewPersistError(
          error instanceof Error ? error.message : String(error),
        );
      });
    return () => {
      cancelled = true;
    };
  }, [open, weekStart]);
  const recordReviewDecision = () => {
    if (!reviewChoice || !reviewLoaded) return;
    const target = reviewTargetId
      ? items.find((item) => item.id === reviewTargetId)
      : undefined;
    const next = [
      ...reviewDecisions,
      {
        id: `${Date.now()}-${reviewDecisions.length}`,
        at: new Date().toISOString(),
        step: reviewStep,
        targetId: reviewTargetId,
        targetTitle: target?.title ?? null,
        decision: reviewChoice,
        note: reviewNote.trim(),
      },
    ];
    setReviewDecisions(next);
    setReviewTargetId(null);
    setReviewNote("");
    setReviewChoice("");
    const seq = ++reviewSaveSeq.current;
    setReviewPersistState("saving");
    setReviewPersistError("");
    const persistedWeek = weekStart;
    reviewSaveChain.current = reviewSaveChain.current
      .catch(() => {})
      .then(() => service.saveWeeklyReview(persistedWeek, next))
      .then((record) => {
        if (reviewSaveSeq.current !== seq) return;
        setReviewDecisions(record.decisions);
        setReviewPersistState("saved");
      })
      .catch((error) => {
        if (reviewSaveSeq.current !== seq) return;
        setReviewPersistState("error");
        setReviewPersistError(
          error instanceof Error ? error.message : String(error),
        );
      });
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
    reviewLoaded,
    reviewPersistState,
    reviewPersistError,
    recordReviewDecision,
  };
}

export type WeeklyReviewDialogControls = ReturnType<
  typeof useWeeklyReviewDialog
>;
