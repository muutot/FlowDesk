import { useEffect, useRef, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { useModalFocus } from "./modalFocus";

/**
 * Portaled detail shell: the panel is the dialog's initial focus target
 * (tabIndex=-1), Tab stays inside it, the rest of the page is inert while it
 * is open and focus returns to the row that opened it on unmount.
 */
export function TodoDetailOverlay({
  busy,
  onClose,
  children,
}: {
  busy: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  useModalFocus(panelRef, panelRef);
  return (
    <div
      className="todo-detail-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="待办详情"
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      {/* data-popup-host: DateField positions its calendar in this
        element's coordinate space, not the window's. */}
      <div
        ref={panelRef}
        className="todo-detail-panel"
        data-popup-host
        tabIndex={-1}
      >
        {children}
      </div>
    </div>
  );
}

/**
 * Portaled modal shell for the todo-list dialogs. Rendering into document.body
 * keeps the fixed scrim viewport-sized: `.panel` carries backdrop-filter and
 * overflow:hidden, which otherwise make it the containing block for fixed
 * descendants and clip the scrim to the panel. The dialog stays in normal
 * document stacking instead of the native showModal top layer so DropdownSelect
 * menus (portaled to document.body at z-index 1000) remain above the scrim.
 */
export function TodoModal({
  "aria-label": ariaLabel,
  className = "",
  onClose,
  initialFocusRef,
  children,
}: {
  "aria-label": string;
  className?: string;
  onClose: () => void;
  initialFocusRef?: RefObject<HTMLElement | null>;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const preferred = initialFocusRef?.current;
    // A disabled initial target (e.g. the create input in plain browser
    // preview) cannot take focus, so fall through to the first enabled control.
    const target =
      preferred && !preferred.matches(":disabled")
        ? preferred
        : panelRef.current?.querySelector<HTMLElement>(
            'button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])',
          );
    target?.focus();
    return () => {
      if (previous?.isConnected) previous.focus();
    };
  }, [initialFocusRef]);
  // Runs after the mount-focus effect above: focus is already inside the
  // panel, so the shared hook only adds the Tab trap and background inert.
  useModalFocus(panelRef, initialFocusRef);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // Open dropdowns/date pickers consume Escape on document and stop the
      // event here; without a nested layer Escape closes this dialog.
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return createPortal(
    <div
      className="todo-filter-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={ariaLabel}
      data-modal-layer=""
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        className={className ? `dialog ${className}` : "dialog"}
      >
        {children}
      </div>
    </div>,
    document.body,
  );
}
