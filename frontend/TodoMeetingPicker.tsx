import type { ReactPortal, RefObject } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  X,
} from "lucide-react";
import { useModalFocus } from "./modalFocus";
import type { MeetingItem, TodoItem } from "./types";
import {
  MEETING_TODO_LINKS_MAX,
  meetingKind,
  meetingKindLabel,
  meetingOccurrenceLabel,
  meetingTimeRange,
  type MeetingOccurrenceOption,
} from "./meetings";
import { meetingSelectionKey } from "./useTodoMeetingLinks";

/** Mounts the shared modal focus contract for the meeting picker portal. */
export function MeetingPickerFocus({
  panelRef,
  initialFocusRef,
}: {
  panelRef: RefObject<HTMLElement | null>;
  initialFocusRef: RefObject<HTMLElement | null>;
}) {
  useModalFocus(panelRef, initialFocusRef);
  return null;
}

export function TodoMeetingPicker({
  open,
  item,
  meetings,
  busy,
  query: meetingQuery,
  setQuery: setMeetingQuery,
  selected: meetingSelected,
  filteredMeetings,
  linkableMeetings,
  meetingNeedle,
  linkResolutionPending,
  todoLinkState,
  error: meetingPickerError,
  setError: setMeetingPickerError,
  searchRef: meetingPickerSearchRef,
  panelRef: meetingPickerPanelRef,
  onToggle: toggleMeetingSelection,
  onCleanStale: cleanStaleMeetingLinks,
  onConfirm: confirmMeetingLinks,
  onClose: closeMeetingPicker,
}: {
  open: boolean;
  item: TodoItem;
  meetings: MeetingItem[];
  busy: boolean;
  query: string;
  setQuery: (value: string) => void;
  selected: string[];
  filteredMeetings: MeetingOccurrenceOption[];
  linkableMeetings: MeetingOccurrenceOption[];
  meetingNeedle: string;
  linkResolutionPending: boolean;
  todoLinkState: (
    todoIds: readonly string[],
  ) => { valid: string[]; stale: string[]; atLimit: boolean } | null;
  error: string;
  setError: (message: string) => void;
  searchRef: RefObject<HTMLInputElement | null>;
  panelRef: RefObject<HTMLDivElement | null>;
  onToggle: (key: string, selected: boolean) => void;
  onCleanStale: (meeting: MeetingItem, occurrenceDate: string) => void;
  onConfirm: () => void;
  onClose: () => void;
}): ReactPortal | null {
  if (!open) return null;
  return createPortal(
          <div
            className="meeting-link-overlay"
            role="dialog"
            aria-modal="true"
            aria-label="添加关联会议"
            onClick={(event) => {
              if (event.target === event.currentTarget) closeMeetingPicker();
            }}
          >
            <div className="meeting-link-dialog" ref={meetingPickerPanelRef}>
              <div className="meeting-link-dialog-head">
                <div>
                  <span className="eyebrow">LINK MEETINGS</span>
                  <h2>添加关联会议</h2>
                </div>
                <button
                  type="button"
                  className="icon-button"
                  aria-label="关闭添加关联会议"
                  disabled={busy}
                  onClick={closeMeetingPicker}
                >
                  <X size={15} />
                </button>
              </div>

              {meetingPickerError && (
                <div className="error-banner" role="alert">
                  <span>{meetingPickerError}</span>
                  <button
                    type="button"
                    onClick={() => setMeetingPickerError("")}
                  >
                    知道了
                  </button>
                </div>
              )}

              {meetings.length === 0 ? (
                <p className="meeting-link-empty">
                  还没有会议，请先到「会议」页签创建后再来关联。
                </p>
              ) : linkableMeetings.length === 0 ? (
                <p className="meeting-link-empty">
                  所有会议日程都已关联到这条待办。
                </p>
              ) : (
                <>
                  <input
                    ref={meetingPickerSearchRef}
                    type="search"
                    className="meeting-link-search"
                    aria-label="搜索会议"
                    placeholder="搜索会议主题、地点或日期"
                    value={meetingQuery}
                    onChange={(event) => setMeetingQuery(event.target.value)}
                  />
                  <div className="meeting-link-picker-meta">
                    可关联 {linkableMeetings.length} 个日程
                    {meetingNeedle
                      ? ` · 匹配 ${filteredMeetings.length} 个`
                      : ""}
                    {meetingSelected.length > 0
                      ? ` · 已选 ${meetingSelected.length} 个`
                      : ""}
                    {linkResolutionPending
                      ? " · 正在检查失效关联…"
                      : ""}
                    {" · 勾选后点击「关联所选」保存"}
                  </div>
                  {filteredMeetings.length === 0 ? (
                    <p className="meeting-link-empty">
                      没有匹配的会议日程。
                    </p>
                  ) : (
                    <div
                      className="meeting-link-list"
                      role="group"
                      aria-label="选择关联会议"
                    >
                      {filteredMeetings.map((option) => {
                        const { meeting, date, data } = option;
                        const kind = meetingKind(meeting);
                        const linkState = todoLinkState(data.todo_ids);
                        const atLimit = linkState
                          ? linkState.atLimit
                          : data.todo_ids.length >= MEETING_TODO_LINKS_MAX;
                        const staleCount = linkState?.stale.length ?? 0;
                        const key = meetingSelectionKey(meeting.id, date);
                        const selected = meetingSelected.includes(key);
                        const label = meetingOccurrenceLabel(meeting, date);
                        return (
                          <label
                            key={key}
                            className={
                              "meeting-link-row meeting-link-meeting meeting-kind-" +
                              kind +
                              (selected ? " selected" : "") +
                              (atLimit ? " disabled" : "")
                            }
                          >
                            <input
                              type="checkbox"
                              checked={selected}
                              disabled={
                                busy || atLimit || linkResolutionPending
                              }
                              aria-label={`${selected ? "取消选择会议" : "选择会议"}：${label}`}
                              onChange={(event) =>
                                toggleMeetingSelection(
                                  key,
                                  event.target.checked,
                                )
                              }
                            />
                            <span className="meeting-link-row-main">
                              <span className="meeting-link-row-title">
                                {meeting.title}
                              </span>
                              <span className="meeting-link-row-meta">
                                <span className="meeting-kind-badge">
                                  <i
                                    className="meeting-kind-dot"
                                    aria-hidden="true"
                                  />
                                  {meetingKindLabel(kind)}
                                </span>
                                <span className="meeting-link-meta-text">
                                  {date} · {meetingTimeRange(meeting)}
                                </span>
                                {data.location && (
                                  <span className="meeting-link-meta-text">
                                    {data.location}
                                  </span>
                                )}
                              </span>
                              {atLimit && (
                                <span className="meeting-link-row-note">
                                  已达 {MEETING_TODO_LINKS_MAX} 条待办关联上限
                                </span>
                              )}
                              {staleCount > 0 && (
                                <span className="meeting-link-row-note">
                                  含 {staleCount} 条已删除待办，不计入上限
                                  <button
                                    type="button"
                                    className="text-button meeting-link-clean"
                                    disabled={busy}
                                    onClick={(event) => {
                                      event.preventDefault();
                                      event.stopPropagation();
                                      cleanStaleMeetingLinks(meeting, date);
                                    }}
                                  >
                                    清理失效关联
                                  </button>
                                </span>
                              )}
                            </span>
                          </label>
                        );
                      })}
                    </div>
                  )}
                </>
              )}

              <div className="meeting-link-dialog-actions">
                <button
                  type="button"
                  className="secondary-button"
                  disabled={busy}
                  onClick={closeMeetingPicker}
                >
                  取消
                </button>
                <button
                  type="button"
                  className="primary-button"
                  disabled={
                    busy ||
                    linkResolutionPending ||
                    meetingSelected.length === 0
                  }
                  onClick={() => void confirmMeetingLinks()}
                >
                  <Check size={14} aria-hidden="true" />
                  {busy
                    ? "关联中…"
                    : meetingSelected.length > 0
                      ? `关联所选 (${meetingSelected.length})`
                      : "关联所选"}
                </button>
              </div>
            </div>
          </div>,
          document.body,
  );
}
