import { X } from "lucide-react";
import { TodoModal } from "./TodoModal";

export function TodoDeleteDialog({
  title,
  message,
  note,
  confirmLabel = "确认删除",
  onCancel,
  onConfirm,
}: {
  title: string;
  message: string;
  note?: string;
  confirmLabel?: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <TodoModal aria-label={title} onClose={onCancel}>
      <div className="dialog-heading">
        <h2>{title}</h2>
        <button
          className="icon-button"
          aria-label="关闭对话框"
          onClick={onCancel}
        >
          <X size={18} />
        </button>
      </div>
      <p className="todo-delete-warning">{message}</p>
      {note && (
        <p className="todo-filter-note" data-testid="todo-clear-snapshot-note">
          {note}
        </p>
      )}
      <div className="todo-delete-actions">
        <button type="button" className="secondary-button" onClick={onCancel}>
          取消
        </button>
        <button type="button" className="danger-button" onClick={onConfirm}>
          {confirmLabel}
        </button>
      </div>
    </TodoModal>
  );
}
