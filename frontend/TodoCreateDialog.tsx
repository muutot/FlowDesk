import type { RefObject, Dispatch, SetStateAction } from "react";
import { Plus, X } from "lucide-react";
import * as service from "./service";
import type { QuickAddResult, QuickAddToken } from "./quickAdd";
import { TODO_TITLE_MAX } from "./todos";
import { TodoModal } from "./TodoModal";

export function TodoCreateDialog({
  composeRef,
  draft,
  setDraft,
  setCancelledQuickAddTokens,
  quickAddJoinMyDay,
  setQuickAddJoinMyDay,
  quickAdd,
  quickAddTokens,
  quickAddCanJoinMyDay,
  quickAddHint,
  createError,
  setCreateError,
  busy,
  onClose: closeCreate,
  onSubmit: add,
}: {
  composeRef: RefObject<HTMLInputElement | null>;
  draft: string;
  setDraft: (draft: string) => void;
  cancelledQuickAddTokens: string[];
  setCancelledQuickAddTokens: Dispatch<SetStateAction<string[]>>;
  quickAddJoinMyDay: boolean;
  setQuickAddJoinMyDay: (value: boolean) => void;
  quickAdd: QuickAddResult;
  quickAddTokens: QuickAddToken[];
  quickAddCanJoinMyDay: boolean;
  quickAddHint: string;
  createError: string;
  setCreateError: (message: string) => void;
  busy: boolean;
  onClose: () => void;
  onSubmit: () => void;
}) {
  return (
        <TodoModal
          aria-label="新建待办"
          className="todo-create-dialog"
          initialFocusRef={composeRef}
          onClose={closeCreate}
        >
          <div className="dialog-heading">
            <h2>新建待办</h2>
            <button
              type="button"
              className="icon-button"
              aria-label="关闭新建待办"
              disabled={busy}
              onClick={closeCreate}
            >
              <X size={14} />
            </button>
          </div>
          {!service.desktop && !service.todosDemo && (
            <p className="todo-create-note">
              浏览器预览不会保存待办：请使用桌面端，或打开 ?demo=1 演示模式。
            </p>
          )}
          <form
            className="todo-compose todo-create-form"
            onSubmit={(e) => {
              e.preventDefault();
              add();
            }}
          >
            <div className="todo-compose-field">
              <input
                ref={composeRef}
                aria-label="新增待办"
                aria-describedby="todo-quick-add-hint"
                placeholder="要做什么？可写“明天 15:00 !高 #工作”"
                maxLength={TODO_TITLE_MAX}
                value={draft}
                disabled={!service.desktop && !service.todosDemo}
                onChange={(e) => {
                  setDraft(e.target.value);
                  setCancelledQuickAddTokens([]);
                  if (createError) setCreateError("");
                }}
              />
              <div
                id="todo-quick-add-hint"
                className="todo-quick-hint"
                role="status"
              >
                {quickAddHint}
              </div>
              {quickAddTokens.length > 0 && (
                <div
                  className="todo-quick-tokens"
                  aria-label="快速添加识别字段"
                >
                  {quickAddTokens.map((token) => (
                    <button
                      key={token.id}
                      type="button"
                      className="todo-quick-token"
                      aria-pressed={!token.cancelled}
                      aria-label={
                        token.cancelled
                          ? `恢复识别${token.label}`
                          : `取消识别${token.label}`
                      }
                      onClick={() =>
                        setCancelledQuickAddTokens((current) =>
                          current.includes(token.id)
                            ? current.filter((id) => id !== token.id)
                            : [...current, token.id],
                        )
                      }
                    >
                      {token.cancelled ? `恢复 ${token.label}` : token.label}
                    </button>
                  ))}
                </div>
              )}
            </div>
            {createError && (
              <p className="error-text todo-create-error" role="alert">
                {createError}
              </p>
            )}
            <div className="todo-create-actions">
              <label className="todo-quick-join">
                <input
                  type="checkbox"
                  checked={quickAddJoinMyDay}
                  disabled={
                    (!service.desktop && !service.todosDemo) ||
                    busy ||
                    !quickAddCanJoinMyDay
                  }
                  aria-label="保存并加入我的今天"
                  onChange={(e) => setQuickAddJoinMyDay(e.target.checked)}
                />
                保存并加入我的今天
              </label>
              <div className="todo-create-buttons">
                <button
                  type="button"
                  className="secondary-button"
                  disabled={busy}
                  onClick={closeCreate}
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="primary-button"
                  disabled={
                    (!service.desktop && !service.todosDemo) ||
                    busy ||
                    !draft.trim()
                  }
                >
                  <Plus size={14} aria-hidden="true" />
                  添加
                </button>
              </div>
            </div>
          </form>
        </TodoModal>
  );
}
