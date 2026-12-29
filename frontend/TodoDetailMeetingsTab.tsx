import {
  ChevronRight,
  Plus,
  X,
} from "lucide-react";
import type { MeetingItem, TodoItem } from "./types";
import {
  isMeetingOccurrenceDate,
  meetingKind,
  meetingKindLabel,
  meetingOccurrenceData,
  meetingOccurrenceLabel,
  meetingTimeRange,
  type LinkedMeeting,
} from "./meetings";
import { meetingSelectionKey } from "./useTodoMeetingLinks";

export function TodoDetailMeetingsTab({
  item,
  meetings,
  busy,
  linkedMeetings,
  linkResolutionPending,
  todoLinkState,
  onOpenMeeting,
  onToggleMeetingLink: toggleMeetingLink,
  onOpenPicker: openMeetingPicker,
}: {
  item: TodoItem;
  meetings: MeetingItem[];
  busy: boolean;
  linkedMeetings: LinkedMeeting[];
  linkResolutionPending: boolean;
  todoLinkState: (
    todoIds: readonly string[],
  ) => { valid: string[]; stale: string[]; atLimit: boolean } | null;
  onOpenMeeting: (meeting: MeetingItem, occurrenceDate: string) => void;
  onToggleMeetingLink: (target: LinkedMeeting, linked: boolean) => void;
  onOpenPicker: () => void;
}) {
  return (
        <section className="todo-subsection meeting-links-section">
          <div className="meeting-links-toolbar">
            <div className="todo-tab-meta">
              {linkedMeetings.length > 0
                ? `${linkedMeetings.length} 个关联日程`
                : "只显示已关联的会议"}
            </div>
            <button
              type="button"
              className="secondary-button meeting-link-add"
              disabled={busy || meetings.length === 0}
              onClick={openMeetingPicker}
            >
              <Plus size={13} aria-hidden="true" />
              添加关联
            </button>
          </div>
          {meetings.length === 0 ? (
            <p className="meeting-link-empty">
              还没有会议，请先到「会议」页签创建后再来关联。
            </p>
          ) : linkedMeetings.length === 0 ? (
            <div className="meeting-link-empty-card">
              <p className="meeting-link-empty">
                还没有关联会议，点击「添加关联」搜索并选择可关联的会议。
              </p>
            </div>
          ) : (
            <ul className="meeting-linked-list" aria-label="已关联会议">
              {linkedMeetings.map(({ meeting, occurrenceDate }) => {
                const kind = meetingKind(meeting);
                const content = meetingOccurrenceData(meeting, occurrenceDate);
                const label = meetingOccurrenceLabel(meeting, occurrenceDate);
                const orphan =
                  meeting.repeat !== "none" &&
                  !isMeetingOccurrenceDate(meeting, occurrenceDate);
                return (
                  <li
                    key={meetingSelectionKey(meeting.id, occurrenceDate)}
                    className={`meeting-linked-item meeting-kind-${kind}`}
                  >
                    <button
                      type="button"
                      className="meeting-linked-main meeting-linked-jump"
                      disabled={busy}
                      data-tip={`打开会议：${label}`}
                      aria-label={`打开会议：${label}`}
                      onClick={() => onOpenMeeting(meeting, occurrenceDate)}
                    >
                      <span className="meeting-link-row-title">
                        {meeting.title}
                        <ChevronRight
                          size={13}
                          className="meeting-link-jump-icon"
                          aria-hidden="true"
                        />
                      </span>
                      <span className="meeting-link-row-meta">
                        <span className="meeting-kind-badge">
                          <i className="meeting-kind-dot" aria-hidden="true" />
                          {meetingKindLabel(kind)}
                        </span>
                        {orphan && (
                          <span className="meeting-link-meta-tag meeting-orphan-tag">
                            不在当前周期
                          </span>
                        )}
                        <span className="meeting-link-meta-text">
                          {occurrenceDate} · {meetingTimeRange(meeting)}
                        </span>
                        {content.location && (
                          <span className="meeting-link-meta-text">
                            {content.location}
                          </span>
                        )}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="text-button meeting-unlink-button"
                      disabled={busy || linkResolutionPending}
                      aria-label={`取消关联会议：${label}`}
                      onClick={() =>
                        toggleMeetingLink({ meeting, occurrenceDate }, false)
                      }
                    >
                      <X size={12} aria-hidden="true" />
                      取消关联
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
          <p className="meeting-field-hint">
            这里只显示已关联的会议日程；点击会议可打开对应日期的编辑，取消关联会立即保存，会议弹窗里也会同步更新。周期会议只关联所选日期的那一次；已不在当前周期的关联会标记为「不在当前周期」，仍可在这里取消关联。
          </p>
        </section>
  );
}
