import type { TodoItem } from "./types";
import { Panel, Note } from "./components";
import {
  buildTodoTree,
  dueState,
  formatDueLabel,
  isImportantTodo,
  todayKeyOf,
} from "./todos";

/**
 * Eisenhower matrix over the same flat list. A task is "urgent" when it is due
 * today or earlier; "important" means high priority only. Undated tasks are
 * not urgent, so they cannot silently crowd the urgent quadrants.
 */
export default function TodoQuadrants({
  items,
  onOpen,
}: {
  items: TodoItem[];
  onOpen: (item: TodoItem) => void;
}) {
  const today = todayKeyOf(new Date());
  const groups = {
    do: [] as TodoItem[],
    plan: [] as TodoItem[],
    delegate: [] as TodoItem[],
    eliminate: [] as TodoItem[],
  };
  for (const { parent } of buildTodoTree(items)) {
    if (parent.done) continue;
    const urgent = Boolean(parent.due_date && parent.due_date <= today);
    const important = isImportantTodo(parent);
    const key =
      urgent && important
        ? "do"
        : important
          ? "plan"
          : urgent
            ? "delegate"
            : "eliminate";
    groups[key].push(parent);
  }

  const card = (
    title: string,
    eyebrow: string,
    hint: string,
    key: keyof typeof groups,
  ) => (
    <Panel
      title={title}
      eyebrow={eyebrow}
      action={<span className="panel-tag">{groups[key].length} 条</span>}
    >
      {groups[key].length === 0 ? (
        <p className="todo-hint">{hint}</p>
      ) : (
        <ul className="todo-list">
          {groups[key].map((item) => (
            <li key={item.id} className="todo-row">
              <div
                className="todo-body"
                role="button"
                tabIndex={0}
                onClick={() => onOpen(item)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    onOpen(item);
                  }
                }}
              >
                <b>{item.title}</b>
                <small>
                  {item.due_date && (
                    <span className={"todo-due " + dueState(item)}>
                      {formatDueLabel(item)}
                    </span>
                  )}
                  {item.tags.map((tag) => (
                    <span key={tag} className="todo-tag">
                      {tag}
                    </span>
                  ))}
                </small>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );

  return (
    <>
      <div className="todo-quadrant-grid">
        {card("立即做", "DO FIRST", "没有又紧急又重要的事。", "do")}
        {card("计划做", "SCHEDULE", "没有重要但不紧急的事。", "plan")}
        {card("尽快做", "DELEGATE", "没有紧急但不重要的事。", "delegate")}
        {card("有空做", "ELIMINATE", "没有不紧急也不重要的事。", "eliminate")}
      </div>
      <Note>
        紧急 = 截止日期在今天或之前；重要 = 高优先级（priority &gt;=
        3）；中优先级不算重要。按现有字段自动落位，不需要额外输入。
      </Note>
    </>
  );
}
