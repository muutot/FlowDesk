import { useRef, useState } from "react";
import * as service from "./service";
import type { TodoItem } from "./types";
import {
  TODO_DEPTH_ERROR,
  TODO_MAX_CHILDREN,
  TODO_MAX_DEPTH,
  TODO_TOO_MANY_CHILDREN_ERROR,
  findTodoNode,
  validateTodoTitle,
  type TodoNode,
} from "./todos";

/** Finished rows cannot take new sub-items: a fresh active child under a
 *  completed/archived parent would be promoted to a top-level row in the list. */
export const TODO_FINISHED_SUB_ERROR = "已完成或已归档的待办不能添加子项";

export function useTodoDetailSubs({
  item,
  subtree,
  stats,
  itemDepth,
  run,
  setError,
}: {
  item: TodoItem;
  subtree: TodoNode | null;
  stats: { total: number; done: number };
  itemDepth: number;
  run: (
    fn: () => Promise<unknown>,
    scope?: "todos" | "meetings",
  ) => Promise<boolean>;
  setError: (message: string) => void;
}) {
  const [subDraft, setSubDraft] = useState("");
  /** Row that the next sub-item should be attached to; null = this item. */
  const [subTargetId, setSubTargetId] = useState<string | null>(null);
  const [editingChildId, setEditingChildId] = useState<string | null>(null);
  const [childEditDraft, setChildEditDraft] = useState("");
  const subInputRef = useRef<HTMLInputElement | null>(null);

  const subTargetNode =
    subTargetId && subTargetId !== item.id
      ? findTodoNode(subtree ? [subtree] : [], subTargetId)
      : null;
  const effectiveSubTargetId = subTargetNode ? subTargetNode.item.id : item.id;
  const subParentDepth =
    effectiveSubTargetId === item.id
      ? itemDepth
      : (subTargetNode?.depth ?? itemDepth);
  const subParentFinished = subTargetNode
    ? subTargetNode.item.done || subTargetNode.item.archived
    : item.done || item.archived;
  const subParentCanAdd = subParentDepth < TODO_MAX_DEPTH && !subParentFinished;
  const subTargetDirectCount = subTargetNode
    ? subTargetNode.children.length
    : stats.total;
  const subTargetFull = subTargetDirectCount >= TODO_MAX_CHILDREN;
  const subTargetAcceptsChildren = subParentCanAdd && !subTargetFull;
  const subTargetTitle = subTargetNode?.item.title ?? null;

  const addSub = () => {
    if (subParentFinished) {
      setError(TODO_FINISHED_SUB_ERROR);
      return;
    }
    if (!subParentCanAdd) {
      setError(TODO_DEPTH_ERROR);
      return;
    }
    if (subTargetFull) {
      setError(TODO_TOO_MANY_CHILDREN_ERROR);
      return;
    }
    const bad = validateTodoTitle(subDraft);
    if (bad) {
      setError(bad);
      return;
    }
    const title = subDraft.trim();
    void run(() =>
      service.createTodo({ title, parent_id: effectiveSubTargetId }),
    ).then((ok) => {
      if (ok) setSubDraft("");
    });
  };

  const startSubTarget = (child: TodoItem) => {
    setSubTargetId(child.id);
    setError("");
    subInputRef.current?.focus();
  };

  const startChildEdit = (child: TodoItem) => {
    setEditingChildId(child.id);
    setChildEditDraft(child.title);
    setError("");
  };

  const cancelChildEdit = () => setEditingChildId(null);

  const saveChildEdit = (child: TodoItem) => {
    const invalid = validateTodoTitle(childEditDraft);
    if (invalid) {
      setError(invalid);
      return;
    }
    const title = childEditDraft.trim();
    if (title === child.title) {
      setEditingChildId(null);
      return;
    }
    void run(() => service.updateTodo(child.id, { title })).then((ok) => {
      if (ok) setEditingChildId(null);
    });
  };

  return {
    subDraft,
    setSubDraft,
    subTargetId,
    setSubTargetId,
    effectiveSubTargetId,
    subTargetNode,
    subTargetTitle,
    subParentFinished,
    subParentCanAdd,
    subTargetFull,
    subTargetAcceptsChildren,
    subInputRef,
    editingChildId,
    setEditingChildId,
    childEditDraft,
    setChildEditDraft,
    startSubTarget,
    startChildEdit,
    cancelChildEdit,
    addSub,
    saveChildEdit,
  };
}
