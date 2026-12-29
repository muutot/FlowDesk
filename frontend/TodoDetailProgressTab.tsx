import {
  Check,
  Plus,
  Trash2,
} from "lucide-react";
import type { TodoItem } from "./types";
import {
  TODO_PROGRESS_MAX,
  formatTodoTime,
} from "./todos";
import type { ProgressEditTarget } from "./todoProgressEdit";

export function TodoDetailProgressTab({
  item,
  progressDraft,
  setProgressDraft,
  editingProgressIndex,
  progressEditDraft,
  setProgressEditDraft,
  busy,
  onAdd: addProgress,
  onStartEdit: startProgressEdit,
  onSaveEdit: saveProgressEdit,
  onDelete: deleteProgress,
  onCancelEdit: setEditingProgress,
}: {
  item: TodoItem;
  progressDraft: string;
  setProgressDraft: (value: string) => void;
  editingProgress: ProgressEditTarget | null;
  editingProgressIndex: number | null;
  progressEditDraft: string;
  setProgressEditDraft: (value: string) => void;
  busy: boolean;
  onAdd: () => void;
  onStartEdit: (entry: TodoItem["progress"][number]) => void;
  onSaveEdit: (index: number) => void;
  onDelete: (index: number) => void;
  onCancelEdit: (target: null) => void;
}) {
  return (
        <section className="todo-subsection">
          {/* Same as the sub-items tab: the tab is the heading, so only the
              status line is left here. */}
          <div className="todo-tab-meta">
            {item.progress.length > 0
              ? `${item.progress.length} 条记录`
              : "每次 push 完写下一条，回顾时能看到过程"}
          </div>
          {item.progress.length > 0 && (
            <ul className="todo-progress-list">
              {/* Newest first: the log is read from the latest push backwards. */}
              {item.progress
                .map((entry, index) => ({ entry, index }))
                .reverse()
                .map(({ entry, index }) => (
                <li key={`${entry.at}-${index}`}>
                  <div>
                    {editingProgressIndex === index ? (
                      <input
                        autoFocus
                        aria-label="修改进展"
                        maxLength={TODO_PROGRESS_MAX}
                        value={progressEditDraft}
                        onChange={(e) => setProgressEditDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            saveProgressEdit(index);
                          } else if (e.key === "Escape") {
                            e.preventDefault();
                            e.stopPropagation();
                            setEditingProgress(null);
                          }
                        }}
                      />
                    ) : (
                      <b
                        role="button"
                        tabIndex={0}
                        data-tip="点击修改进展"
                        onClick={() => startProgressEdit(entry)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            startProgressEdit(entry);
                          }
                        }}
                      >
                        {entry.text}
                      </b>
                    )}
                    <small>
                      {formatTodoTime(entry.at)}
                      {editingProgressIndex !== index && " · 点击修改"}
                    </small>
                  </div>
                  {editingProgressIndex === index ? (
                    <button
                      type="button"
                      className="todo-progress-save"
                      aria-label="保存进展修改"
                      disabled={busy}
                      onClick={() => saveProgressEdit(index)}
                    >
                      <Check size={13} />
                    </button>
                  ) : (
                    <button
                      type="button"
                      aria-label="删除这条进展"
                      disabled={busy}
                      onClick={() => deleteProgress(index)}
                    >
                      <Trash2 size={12} />
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
          <form
            className="todo-compose"
            onSubmit={(e) => {
              e.preventDefault();
              addProgress();
            }}
          >
            <input
              aria-label="新增进展"
              placeholder="记录进展，回车添加"
              value={progressDraft}
              onChange={(e) => setProgressDraft(e.target.value)}
            />
            <button
              type="submit"
              className="secondary-button"
              disabled={busy || !progressDraft.trim()}
            >
              <Plus size={13} />
              记录
            </button>
          </form>
        </section>
  );
}
