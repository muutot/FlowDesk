import type { TodoItem } from "./types";
import { Panel, Note } from "./components";
import {
  buildTodoTreeNested,
  dueState,
  formatDueLabel,
  isImportantTodo,
  quadrantRowsForRoot,
  todayKeyOf,
  type TodoQuadrantRow,
} from "./todos";

type QuadrantKey = "do" | "plan" | "delegate" | "eliminate";

/**
 * Eisenhower matrix over the same flat list. A task is "urgent" when it is due
 * today or earlier; "important" means high priority only. Undated tasks are
 * not urgent, so they cannot silently crowd the urgent quadrants.
 *
 * Each top-level task still picks its quadrant by its own fields, and its due
 * date and tags stay on the row, but the row names the deepest open sub-item
 * beneath it as a "-"-joined path (a-b-d). Completed children are omitted;
 * when all of a node's children are done only that parent is listed. Clicking
 * a row opens the deepest item it names.
 */
export default function TodoQuadrants({
  items,
  onOpen,
}: {
  items: TodoItem[];
  onOpen: (item: TodoItem) => void;
}) {
  const today = todayKeyOf(new Date());
  const groups: Record<QuadrantKey, TodoQuadrantRow[]> = {
    do: [],
    plan: [],
    delegate: [],
    eliminate: [],
  };
  for (const root of buildTodoTreeNested(items)) {
    const parent = root.item;
    if (parent.done) continue;
    const urgent = Boolean(parent.due_date && parent.due_date <= today);
    const important = isImportantTodo(parent);
    const key: QuadrantKey =
      urgent && important
        ? "do"
        : important
          ? "plan"
          : urgent
            ? "delegate"
            : "eliminate";
    groups[key].push(...quadrantRowsForRoot(root));
  }

  const card = (
    title: string,
    eyebrow: string,
    hint: string,
    key: QuadrantKey,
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
          {groups[key].map(({ root, item, path }) => {
            const label = path.join("-");
            return (
              <li key={item.id} className="todo-row">
                <div
                  className="todo-body"
                  role="button"
                  tabIndex={0}
                  data-tip={label}
                  onClick={() => onOpen(item)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      onOpen(item);
                    }
                  }}
                >
                  <b>{label}</b>
                  <small>
                    {root.due_date && (
                      <span className={"todo-due " + dueState(root)}>
                        {formatDueLabel(root)}
                      </span>
                    )}
                    {root.tags.map((tag) => (
                      <span key={tag} className="todo-tag">
                        {tag}
                      </span>
                    ))}
                  </small>
                </div>
              </li>
            );
          })}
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
        紧急 = 顶层条目截止日期在今天或之前；重要 = 顶层条目高优先级（priority
        &gt;=
        3），中优先级不算重要。顶层条目按现有字段自动落位，不需要额外输入；子项按“父项-子项”路径展开到最深层（如
        a-b-d、a-c），子项全部完成时只显示父项（父项也已完成则整条隐藏）。
      </Note>
    </>
  );
}
