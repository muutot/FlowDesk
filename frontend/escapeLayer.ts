import { useEffect, useRef } from "react";

/** Minimal event surface so the layered-Escape rule is unit-testable. */
export interface EscapeLikeEvent {
  key: string;
  defaultPrevented: boolean;
  preventDefault(): void;
  stopPropagation(): void;
}

/**
 * Consume Escape for the innermost dismissible layer. Callers closer to the
 * trigger (document listeners, inline editors) run before outer window
 * handlers; both `defaultPrevented` and `stopPropagation` signal ownership.
 */
export function consumeEscape(event: EscapeLikeEvent): boolean {
  if (event.key !== "Escape" || event.defaultPrevented) return false;
  event.preventDefault();
  event.stopPropagation();
  return true;
}

export type DetailEscapeAction =
  | "ignore"
  | "close-meeting-picker"
  | "cancel-child-edit"
  | "cancel-progress-edit"
  | "close-detail";

export interface DetailEscapeContext {
  defaultPrevented: boolean;
  targetInDialog: boolean;
  popupOpen: boolean;
  meetingPickerOpen: boolean;
  editingChildId: string | null;
  editingProgressIndex: number | null;
  typing: boolean;
}

/**
 * Decide what Escape should dismiss inside TodoDetail. Inner layers win:
 * popovers/inline inputs stop the event before it reaches this handler, and a
 * still-fresh event first closes the meeting picker, then cancellable inline
 * edits, then ignores text-field Escape, and only then closes the panel. A
 * native dialog (delete confirmation) or an open popup layer owns Escape.
 */
export function resolveDetailEscape(
  context: DetailEscapeContext,
): DetailEscapeAction {
  if (context.defaultPrevented) return "ignore";
  if (context.targetInDialog || context.popupOpen) return "ignore";
  if (context.meetingPickerOpen) return "close-meeting-picker";
  if (context.editingChildId !== null) return "cancel-child-edit";
  if (context.editingProgressIndex !== null) return "cancel-progress-edit";
  if (context.typing) return "ignore";
  return "close-detail";
}

export type DetailKeyAction = "ignore" | "navigate-prev" | "navigate-next";

export interface DetailKeyContext {
  key: string;
  targetInDialog: boolean;
  popupOpen: boolean;
  meetingPickerOpen: boolean;
  typing: boolean;
  busy: boolean;
}

/**
 * Decide whether an Arrow key may request previous/next navigation. Inner
 * layers (native dialogs, open popups, text fields, the meeting picker) and
 * an in-flight write keep the current panel. An unsaved draft is handled by
 * the shared leave guard (`resolveDetailLeave`) instead of being swallowed
 * here, so keyboard and click navigation follow the same confirm rule.
 */
export function resolveDetailKeyAction(
  context: DetailKeyContext,
): DetailKeyAction {
  if (context.key !== "ArrowUp" && context.key !== "ArrowDown") return "ignore";
  if (
    context.targetInDialog ||
    context.popupOpen ||
    context.meetingPickerOpen ||
    context.typing ||
    context.busy
  )
    return "ignore";
  return context.key === "ArrowUp" ? "navigate-prev" : "navigate-next";
}

export interface DetailLeaveContext {
  dirty: boolean;
  busy: boolean;
}

/** Prompt shown before leaving a detail editor with an unsaved draft. */
export const DETAIL_UNSAVED_CONFIRM =
  "当前待办有未保存的修改，确定放弃修改并离开吗？";

/**
 * Decide whether a detail leave action (navigate, open parent/child, jump to
 * a linked meeting, close, backdrop) may run. An in-flight write always
 * blocks without prompting; a clean draft leaves immediately; an unsaved
 * draft asks for confirmation before discarding.
 */
export function resolveDetailLeave(
  context: DetailLeaveContext,
  confirmDiscard: () => boolean,
): boolean {
  if (context.busy) return false;
  if (!context.dirty) return true;
  return confirmDiscard();
}

/**
 * Dismiss an open popover on Escape and stop the key from reaching outer
 * window handlers (detail panels, editors, modals). Registered on document
 * bubble so React inline-edit handlers at the root run first.
 */
export function useEscapeDismiss(open: boolean, onDismiss: () => void): void {
  const dismissRef = useRef(onDismiss);
  useEffect(() => {
    dismissRef.current = onDismiss;
  }, [onDismiss]);
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (!consumeEscape(event)) return;
      dismissRef.current();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open]);
}
