import { useState } from "react";
import * as service from "./service";
import type { TodoItem, TodoProgress } from "./types";
import { validateTodoProgress } from "./todos";
import {
  resolveProgressEditIndex,
  type ProgressEditTarget,
} from "./todoProgressEdit";

export function useTodoProgressEditor({
  item,
  run,
  setError,
}: {
  item: TodoItem;
  run: (
    fn: () => Promise<unknown>,
    scope?: "todos" | "meetings",
  ) => Promise<boolean>;
  setError: (message: string) => void;
}) {
  const [progressDraft, setProgressDraft] = useState("");
  const [editingProgress, setEditingProgress] =
    useState<ProgressEditTarget | null>(null);
  const editingProgressIndex = resolveProgressEditIndex(
    item.progress,
    editingProgress,
  );
  const [progressEditDraft, setProgressEditDraft] = useState("");

  const addProgress = () => {
    const bad = validateTodoProgress(progressDraft);
    if (bad) {
      setError(bad);
      return;
    }
    const text = progressDraft.trim();
    void run(() => service.addTodoProgress(item.id, text)).then((ok) => {
      if (ok) setProgressDraft("");
    });
  };

  const startProgressEdit = (entry: TodoProgress) => {
    setEditingProgress({ at: entry.at, text: entry.text });
    setProgressEditDraft(entry.text);
    setError("");
  };

  const saveProgressEdit = (index: number) => {
    const invalid = validateTodoProgress(progressEditDraft);
    if (invalid) {
      setError(invalid);
      return;
    }
    const text = progressEditDraft.trim();
    const current = item.progress[index];
    if (!current) {
      setEditingProgress(null);
      return;
    }
    if (text === current.text) {
      setEditingProgress(null);
      setProgressEditDraft("");
      return;
    }
    void run(() => service.updateTodoProgress(item.id, index, text)).then(
      (ok) => {
        if (ok) {
          setEditingProgress(null);
          setProgressEditDraft("");
        }
      },
    );
  };

  const deleteProgress = (index: number) => {
    const editingDeleted = editingProgressIndex === index;
    void run(() => service.deleteTodoProgress(item.id, index)).then((ok) => {
      if (ok && editingDeleted) {
        setEditingProgress(null);
        setProgressEditDraft("");
      }
    });
  };

  return {
    progressDraft,
    setProgressDraft,
    editingProgress,
    editingProgressIndex,
    progressEditDraft,
    setProgressEditDraft,
    setEditingProgress,
    addProgress,
    startProgressEdit,
    saveProgressEdit,
    deleteProgress,
  };
}
