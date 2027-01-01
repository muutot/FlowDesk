import { useId, useRef } from "react";
import { X } from "lucide-react";
import type { TodoItem } from "./types";
import { formatDueLabel } from "./todos";
import type {
  WeeklyReview,
  WeeklyReviewDecision,
  WeeklyReviewStep,
} from "./weeklyReview";
import { DropdownSelect } from "./components";
import { TodoModal } from "./TodoModal";
import { Tabs, tabId, tabPanelId, type TabEntry } from "./components/Tabs";

export function TodoReviewDialog({
  step: reviewStep,
  decisions: reviewDecisions,
  note: reviewNote,
  choice: reviewChoice,
  targetId: reviewTargetId,
  data: reviewData,
  targets: reviewTargets,
  byId,
  onStepChange: setReviewStep,
  onNoteChange: setReviewNote,
  onChoiceChange: setReviewChoice,
  onTargetChange: setReviewTargetId,
  onRecordDecision: recordReviewDecision,
  persistState = "idle",
  persistError = "",
  onClose,
}: {
  step: WeeklyReviewStep;
  decisions: WeeklyReviewDecision[];
  note: string;
  choice: string;
  targetId: string | null;
  data: WeeklyReview;
  targets: Record<WeeklyReviewStep, TodoItem[]>;
  byId: Map<string, TodoItem>;
  onStepChange: (step: WeeklyReviewStep) => void;
  onDecisionsChange: (decisions: WeeklyReviewDecision[]) => void;
  onNoteChange: (note: string) => void;
  onChoiceChange: (choice: string) => void;
  onTargetChange: (id: string | null) => void;
  onRecordDecision: () => void;
  persistState?: "idle" | "loading" | "saving" | "saved" | "error";
  persistError?: string;
  onClose: () => void;
  onOpenCreate: () => void;
}) {
  const reviewTitleRef = useRef<HTMLHeadingElement>(null);
  const tabBaseId = useId();
  const reviewSteps: TabEntry<WeeklyReviewStep>[] = [
    { key: "inbox", label: "1 整理收集箱" },
    { key: "overdue", label: "2 处理逾期" },
    { key: "stale", label: "3 推进停滞" },
    { key: "load", label: "4 检查负荷" },
    { key: "next_week", label: "5 下周重点" },
  ];
  const reviewChoiceOptions: Record<WeeklyReviewStep, string[]> = {
    inbox: ["归类", "安排日期", "删除"],
    overdue: ["补做", "改真实截止", "取消截止"],
    stale: ["补下一步", "重新安排", "放弃"],
    load: ["减少安排", "保持", "拆分任务"],
    next_week: ["选为重点", "保持", "移到下周"],
  };
  const reviewTargetButton = (target: TodoItem) => {
    const selected = reviewTargetId === target.id;
    return (
      <li key={target.id}>
        <button
          type="button"
          className="todo-review-target"
          aria-pressed={selected}
          aria-label={`${selected ? "取消选择" : "选择"}回顾对象：${target.title}`}
          onClick={() => setReviewTargetId(selected ? null : target.id)}
        >
          <span className="todo-body">
            <b>{target.title}</b>
            {target.due_date && <small>{formatDueLabel(target)}</small>}
          </span>
          {selected && <span className="todo-review-selected">已选择</span>}
        </button>
      </li>
    );
  };
  return (
    <TodoModal
      aria-label="周回顾"
      className="todo-review-dialog"
      initialFocusRef={reviewTitleRef}
      onClose={onClose}
    >
      <div className="dialog-heading">
        <h2 ref={reviewTitleRef} tabIndex={-1}>
          周回顾
        </h2>
        <button
          type="button"
          className="icon-button"
          aria-label="关闭周回顾"
          onClick={onClose}
        >
          <X size={14} />
        </button>
      </div>
      <p className="todo-filter-note">
        {reviewData.start} ~ {reviewData.end} ·
        手动整理与决定，不写入待办内容；决定保存在独立的本地报告存储中。
      </p>
      <Tabs
        idBase={tabBaseId}
        className="todo-review-steps"
        ariaLabel="回顾步骤"
        items={reviewSteps}
        value={reviewStep}
        onChange={(step) => {
          setReviewStep(step);
          setReviewChoice("");
          setReviewTargetId(null);
        }}
      />
      <div
        className="todo-review-body"
        id={tabPanelId(tabBaseId, reviewStep)}
        role="tabpanel"
        aria-labelledby={tabId(tabBaseId, reviewStep)}
      >
        {reviewStep === "load" ? (
          <>
            <p>
              本周负荷（已确认实际优先，无会话任务回退估时）{" "}
              {Math.round((reviewData.load.totalMinutes / 60) * 10) / 10} 小时，
              {reviewData.load.byDay.some(
                (day) => day.actualMinutes !== undefined,
              ) &&
                (() => {
                  const actual = reviewData.load.byDay.reduce(
                    (total, day) => total + (day.actualMinutes ?? 0),
                    0,
                  );
                  const estimate = reviewData.load.byDay.reduce(
                    (total, day) => total + (day.estimateMinutes ?? 0),
                    0,
                  );
                  return `其中已确认实际 ${Math.round((actual / 60) * 10) / 10} 小时、回退估时 ${Math.round((estimate / 60) * 10) / 10} 小时；`;
                })()}{" "}
              共 {reviewData.load.taskCount} 项带估时/计时任务。
            </p>
            <div className="todo-review-load">
              {reviewData.load.byDay.map((day) => (
                <span
                  key={day.date}
                  aria-label={`${day.date} · ${day.minutes} 分钟`}
                  data-tip={
                    day.actualMinutes !== undefined
                      ? `${day.date} · 合计 ${day.minutes} 分钟（已确认实际 ${day.actualMinutes} 分钟 / 回退估时 ${day.estimateMinutes ?? 0} 分钟）`
                      : `${day.date} · ${day.minutes} 分钟`
                  }
                >
                  <i>{day.date.slice(5)}</i>
                  <b
                    style={{
                      height: `${Math.min(100, day.minutes / 3)}%`,
                    }}
                  />
                </span>
              ))}
            </div>
            <div
              className="todo-review-targets"
              role="group"
              aria-label="选择本周估时任务"
            >
              <ul className="todo-list">
                {reviewTargets.load.slice(0, 8).map(reviewTargetButton)}
              </ul>
            </div>
          </>
        ) : (
          <>
            <p>
              {reviewStep === "inbox"
                ? `${reviewTargets.inbox.length} 项未安排任务等待整理。`
                : reviewStep === "overdue"
                  ? `${reviewTargets.overdue.length} 项逾期，截止日不会被回顾改动。`
                  : reviewStep === "stale"
                    ? `${reviewTargets.stale.length} 项超过 14 天没有新进展。`
                    : `${reviewTargets.next_week.length} 项高优先级任务可成为下周重点。`}
            </p>
            <ul className="todo-list">
              {reviewTargets[reviewStep].slice(0, 8).map(reviewTargetButton)}
            </ul>
          </>
        )}
        <label className="todo-review-choice">
          本步决定
          <DropdownSelect
            ariaLabel="回顾决定"
            value={reviewChoice}
            options={[
              { value: "", label: "请选择" },
              ...reviewChoiceOptions[reviewStep].map((choice) => ({
                value: choice,
                label: choice,
              })),
            ]}
            onChange={setReviewChoice}
          />
        </label>
        <label className="todo-review-note">
          备注（可选）
          <input
            aria-label="回顾备注"
            value={reviewNote}
            onChange={(e) => setReviewNote(e.target.value)}
          />
        </label>
        <button
          type="button"
          className="primary-button"
          disabled={!reviewChoice}
          onClick={recordReviewDecision}
        >
          记录决定
        </button>
      </div>
      {persistState === "loading" && (
        <p className="todo-review-persist" role="status">
          正在读取本周已保存的决定…
        </p>
      )}
      {persistState === "saving" && (
        <p className="todo-review-persist" role="status">
          正在保存决定到本地报告存储…
        </p>
      )}
      {persistState === "saved" && (
        <p className="todo-review-persist" role="status">
          已保存到本地报告存储，不会改写待办。
        </p>
      )}
      {persistState === "error" && (
        <p
          className="todo-review-persist todo-review-persist-error"
          role="alert"
        >
          决定保存失败：{persistError || "未知错误"}（当前窗口中的决定仍保留）
        </p>
      )}
      {reviewDecisions.length > 0 && (
        <div className="todo-review-decisions" role="status">
          <b>本轮决定 {reviewDecisions.length} 条</b>
          {reviewDecisions.slice(-3).map((decision) => (
            <span key={decision.id}>
              {reviewSteps.find((step) => step.key === decision.step)?.label} ·{" "}
              {decision.decision}
              <span className="todo-review-decision-target">
                {decision.targetId
                  ? (decision.targetTitle ??
                    byId.get(decision.targetId)?.title ??
                    "已移除的对象")
                  : "未选择对象"}
              </span>
              {decision.note ? ` · ${decision.note}` : ""}
            </span>
          ))}
        </div>
      )}
    </TodoModal>
  );
}
