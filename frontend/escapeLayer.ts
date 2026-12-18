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
  meetingPickerOpen: boolean;
  editingChildId: string | null;
  editingProgressIndex: number | null;
  typing: boolean;
}

/**
 * Decide what Escape should dismiss inside TodoDetail. Inner layers win:
 * popovers/inline inputs stop the event before it reaches this handler, and a
 * still-fresh event first closes the meeting picker, then cancellable inline
 * edits, then ignores text-field Escape, and only then closes the panel.
 */
export function resolveDetailEscape(
  context: DetailEscapeContext,
): DetailEscapeAction {
  if (context.defaultPrevented) return "ignore";
  if (context.meetingPickerOpen) return "close-meeting-picker";
  if (context.editingChildId !== null) return "cancel-child-edit";
  if (context.editingProgressIndex !== null) return "cancel-progress-edit";
  if (context.typing) return "ignore";
  return "close-detail";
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
