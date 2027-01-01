import { useEffect, useId, useRef, useState } from "react";
import { ChevronDown, ChevronUp, Plus, X } from "lucide-react";
import * as service from "./service";
import { DateField } from "./DateField";
import { PriorityPicker } from "./PriorityPicker";
import { consumeEscape } from "./escapeLayer";
import { useAppPreferences } from "./useAppPreferences";
import { hideQuickCapture } from "./windowCommands";
import WindowDragRegion from "./WindowDragRegion";
import { TODO_NOTES_MAX, TODO_TITLE_MAX } from "./todos";
import {
  buildQuickCaptureInput,
  createQuickCaptureDraft,
  quickCaptureCharCount,
  validateQuickCaptureDraft,
  type QuickCaptureDraft,
} from "./quickCapture";

/**
 * Small always-on-top capture window opened by the global shortcut or the
 * tray menu. The title is saved literally as a top-level, undated todo;
 * optional fields appear only after expanding so the default path stays one
 * line. Esc or blur closes the window and the backend destroys its WebView.
 */
export default function QuickCapturePage() {
  // Keep the capture window's theme in sync with the main window's local UI
  // preferences. This component only mounts in a visible window.
  useAppPreferences();
  const inputRef = useRef<HTMLInputElement>(null);
  const titleErrorId = useId();
  const notesErrorId = useId();
  const dueErrorId = useId();
  const plannedErrorId = useId();
  const [draft, setDraft] = useState<QuickCaptureDraft>(
    createQuickCaptureDraft,
  );
  const [touched, setTouched] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");
  const canSave = service.desktop || service.todosDemo;
  const errors = validateQuickCaptureDraft(draft);
  const titleCount = quickCaptureCharCount(draft.title);
  const notesCount = quickCaptureCharCount(draft.notes);
  const expandedError =
    draft.expanded && Object.keys(errors).some((key) => key !== "title");

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // Date/priority popovers consume Escape on document first, so reaching
      // the window means no inner layer owns it.
      if (!consumeEscape(event)) return;
      void hideQuickCapture();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const update = (patch: Partial<QuickCaptureDraft>) => {
    setDraft((current) => ({ ...current, ...patch }));
    if (saveError) setSaveError("");
  };

  const save = () => {
    if (saving) return;
    setTouched(true);
    if (!canSave) return;
    if (Object.keys(errors).length > 0) return;
    const input = buildQuickCaptureInput(draft);
    if (!input) return;
    setSaving(true);
    setSaveError("");
    void service
      .createTodo(input)
      .then(() => {
        void hideQuickCapture();
      })
      .catch((error) => setSaveError(String(error)))
      .finally(() => setSaving(false));
  };

  return (
    <WindowDragRegion className="quick-capture-root">
      <section className="quick-capture-card" aria-label="快速添加待办">
        <header className="quick-capture-head" data-window-drag-blank>
          <div>
            <span className="eyebrow">QUICK CAPTURE</span>
            <h1>快速添加待办</h1>
          </div>
          <button
            type="button"
            className="icon-button"
            aria-label="关闭快速添加待办"
            disabled={saving}
            onClick={() => void hideQuickCapture()}
          >
            <X size={14} aria-hidden="true" />
          </button>
        </header>
        {!canSave && (
          <p className="quick-capture-preview-note">
            浏览器预览仅展示界面；请在桌面端使用全局快捷键或托盘菜单快速添加。
          </p>
        )}
        <form
          className="quick-capture-form"
          onSubmit={(event) => {
            event.preventDefault();
            save();
          }}
        >
          <div className="quick-capture-field">
            <label htmlFor="quick-capture-title">待办内容</label>
            <input
              id="quick-capture-title"
              ref={inputRef}
              aria-label="待办内容"
              aria-invalid={touched && errors.title ? true : undefined}
              aria-describedby={
                touched && errors.title ? titleErrorId : undefined
              }
              placeholder="要做什么？标题会按原文保存"
              maxLength={TODO_TITLE_MAX}
              value={draft.title}
              disabled={!canSave || saving}
              autoComplete="off"
              onChange={(event) => update({ title: event.target.value })}
              onBlur={() => {
                if (draft.title.length > 0) setTouched(true);
              }}
            />
            <small className="quick-capture-count" aria-live="polite">
              {titleCount}/{TODO_TITLE_MAX}
            </small>
            {touched && errors.title && (
              <p id={titleErrorId} className="error-text" role="alert">
                {errors.title}
              </p>
            )}
          </div>

          <button
            type="button"
            className="quick-capture-toggle"
            aria-expanded={draft.expanded}
            disabled={saving}
            onClick={() => update({ expanded: !draft.expanded })}
          >
            {draft.expanded ? (
              <ChevronUp size={14} aria-hidden="true" />
            ) : (
              <ChevronDown size={14} aria-hidden="true" />
            )}
            {draft.expanded ? "收起更多字段" : "展开更多字段"}
          </button>

          {draft.expanded && (
            <div className="quick-capture-more">
              <div className="quick-capture-row">
                <div className="quick-capture-field">
                  <span>计划日期</span>
                  <DateField
                    name="quick-capture-planned"
                    value={draft.plannedDate}
                    ariaLabel="计划日期"
                    onChange={(plannedDate) => update({ plannedDate })}
                  />
                  {errors.plannedDate && (
                    <p id={plannedErrorId} className="error-text" role="alert">
                      {errors.plannedDate}
                    </p>
                  )}
                </div>
                <div className="quick-capture-field">
                  <span>截止日期</span>
                  <DateField
                    name="quick-capture-due"
                    value={draft.dueDate}
                    ariaLabel="截止日期"
                    onChange={(dueDate) =>
                      update({
                        dueDate,
                        dueTime: dueDate ? draft.dueTime : "",
                      })
                    }
                  />
                  {errors.dueDate && (
                    <p className="error-text" role="alert">
                      {errors.dueDate}
                    </p>
                  )}
                </div>
              </div>
              <div className="quick-capture-row">
                <label className="quick-capture-field">
                  <span>截止时间</span>
                  <input
                    aria-label="截止时间"
                    aria-invalid={errors.dueTime ? true : undefined}
                    aria-describedby={errors.dueTime ? dueErrorId : undefined}
                    placeholder="HH:MM"
                    inputMode="numeric"
                    maxLength={8}
                    value={draft.dueTime}
                    disabled={!draft.dueDate || saving}
                    onChange={(event) =>
                      update({ dueTime: event.target.value })
                    }
                  />
                  {errors.dueTime && (
                    <p id={dueErrorId} className="error-text" role="alert">
                      {errors.dueTime}
                    </p>
                  )}
                </label>
                <div className="quick-capture-field">
                  <span>优先级</span>
                  <PriorityPicker
                    value={draft.priority}
                    onChange={(priority) => update({ priority })}
                  />
                </div>
              </div>
              <label className="quick-capture-field">
                <span>备注</span>
                <textarea
                  aria-label="备注"
                  aria-invalid={errors.notes ? true : undefined}
                  aria-describedby={errors.notes ? notesErrorId : undefined}
                  rows={3}
                  maxLength={TODO_NOTES_MAX}
                  placeholder="可选，最多 2000 个字符"
                  value={draft.notes}
                  disabled={saving}
                  onChange={(event) => update({ notes: event.target.value })}
                />
                <small className="quick-capture-count" aria-live="polite">
                  {notesCount}/{TODO_NOTES_MAX}
                </small>
                {errors.notes && (
                  <p id={notesErrorId} className="error-text" role="alert">
                    {errors.notes}
                  </p>
                )}
              </label>
            </div>
          )}

          {expandedError && (
            <p className="quick-capture-error-summary" role="status">
              请先修正展开字段中的格式问题。
            </p>
          )}
          {saveError && (
            <p className="error-text" role="alert">
              保存失败：{saveError}
            </p>
          )}

          <div className="quick-capture-actions">
            <span className="quick-capture-hint">
              Esc 关闭 · 标题按原文保存为无日期顶层待办
            </span>
            <button
              type="button"
              className="secondary-button"
              disabled={saving}
              onClick={() => void hideQuickCapture()}
            >
              取消
            </button>
            <button
              type="submit"
              className="primary-button"
              disabled={
                !canSave ||
                saving ||
                !draft.title.trim() ||
                Object.keys(errors).length > 0
              }
            >
              <Plus size={14} aria-hidden="true" />
              {saving ? "保存中…" : "添加待办"}
            </button>
          </div>
        </form>
      </section>
    </WindowDragRegion>
  );
}
