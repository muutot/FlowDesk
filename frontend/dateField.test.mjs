import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import fs from "node:fs";
import { readRustTree } from "./rustModule.mjs";
import { readRustModule } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const source = readFileSync(
  new URL("./DateField.tsx", import.meta.url),
  "utf8",
);
const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("日历普通分桶只显示父项", () => {
  const calendar = readFileSync(
    new URL("./TodoCalendar.tsx", import.meta.url),
    "utf8",
  );

  it("普通分桶先过滤子项再按日期分桶（我的今天覆盖层单独处理子项）", () => {
    expect(calendar).toContain("items.filter((item) => !item.parent_id)");
    expect(calendar).toContain("bucketByDay(parents, start, end)");
  });
});

describe("已完成项移到归档页签管理", () => {
  const page = todoPageSource;
  const archive = readFileSync(
    new URL("./TodoArchive.tsx", import.meta.url),
    "utf8",
  );

  it("日常清单只从活动项构建树，已完成项只在归档中加载和分组", () => {
    expect(page).toContain("const tree = buildTodoTree(ordered)");
    expect(page).not.toContain("doneTree");
    expect(page).toContain("service.listArchivedTodos()");
    expect(page).toContain("<TodoArchive");
    expect(archive).toContain(
      "const tree = useMemo(() => buildTodoTree(ordered), [ordered]);",
    );
    expect(archive).toContain("tree.map(({ parent, children }) =>");
  });
});

describe("父项进度只数子项，不含父项", () => {
  const page = todoPageSource;

  it("分子分母都只看子项统计，不含父项", () => {
    expect(page).toContain("const childStat = summary?.children[item.id];");
    expect(page).toContain(
      "const childTotal = childStat ? childStat.total : children.length;",
    );
    expect(page).toContain("{childDone}/{childTotal}");
    expect(page).not.toContain("children.length + 1");
  });
});

describe("归档只画顶层行，不渲染子项", () => {
  const archive = readFileSync(
    new URL("./TodoArchive.tsx", import.meta.url),
    "utf8",
  );

  it("归档行显示子项数量，不展开 todo-children", () => {
    expect(archive).toContain("tree.map(({ parent, children }) =>");
    expect(archive).toContain("{childCount} 个子项");
    expect(archive).not.toContain("todo-children");
  });
});

describe("进展计数合到详情按钮", () => {
  const page = todoPageSource;

  it("无详情字样，按钮直接显示 N 条进展", () => {
    expect(page).toContain("{item.progress.length} 条进展");
    expect(page).toContain("aria-label={`查看 ");
    const btn = page.indexOf("{item.progress.length} 条进展");
    expect(page.slice(btn - 120, btn)).not.toContain(">详情<");
  });
});

describe("行内编辑与详情不重复", () => {
  const page = todoPageSource;

  it("铅笔按钮启动行内标题编辑，而非再开一次详情", () => {
    const pencil = page.indexOf('aria-label="编辑标题"');
    expect(pencil).toBeGreaterThan(-1);
    const block = page.slice(pencil, pencil + 280);
    expect(block).toContain("setEditingId(item.id)");
    expect(block).toContain("setEditDraft(item.title)");
    expect(block).not.toContain("setDetailId(item.id)");
  });
});

describe("进展与子项行样式统一", () => {
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("进展列表行和子项行用同样的边框/圆角/高度", () => {
    const start = styles.indexOf(".todo-progress-list li {");
    const block = styles.slice(
      start,
      styles.indexOf(".todo-progress-list li > div", start),
    );
    expect(block).toContain("min-height: 40px");
    expect(block).toContain("border: 1px solid");
    expect(block).toContain("border-radius: var(--radius-sm)");
    expect(block).not.toContain("border-left:");
  });
});

describe("优先级与标签列样式统一", () => {
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("优先级用原生 radio 卡片，选中与悬浮各自独立", () => {
    const picker = readFileSync(
      new URL("./PriorityPicker.tsx", import.meta.url),
      "utf8",
    );
    expect(picker).toContain('type="radio"');
    expect(picker).toContain("checked={value === p.value}");
    expect(picker).toContain("PRIORITIES.map");
    expect(styles).toContain(".priority-choice:has(input:checked)");
    expect(styles).toContain(".priority-choice:hover");
    // The old shared-surface segmented control is gone.
    expect(styles).not.toContain(".todo-priority-item");
  });
});

describe("重复字段用主题下拉", () => {
  const detail = todoDetailSource;
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("重复字段不再用原生 select，改用 DropdownSelect 并与输入框同宽", () => {
    expect(detail).toContain("<DropdownSelect");
    expect(detail).toContain('ariaLabel="重复规则"');
    const repeatBlock = detail.slice(
      detail.indexOf("重复规则"),
      detail.indexOf("重复规则") + 500,
    );
    expect(repeatBlock).not.toContain("<select");
    expect(styles).toContain(".todo-field .app-sort-trigger { width: 100%");
  });
});

describe("四项竞品能力接线", () => {
  const page = todoPageSource;
  const quadrants = readFileSync(
    new URL("./TodoQuadrants.tsx", import.meta.url),
    "utf8",
  );
  const detail = todoDetailSource;
  const todos = readModuleSources(new URL("./todos.ts", import.meta.url));
  const calendar = readFileSync(
    new URL("./TodoCalendar.tsx", import.meta.url),
    "utf8",
  );

  it("schema v3 字段与重复规则进入详情补丁", () => {
    expect(detail).toContain('repeat_rule: item.repeat_rule ?? ""');
    expect(detail).toContain("buildTodoPatch(item, draft)");
    expect(todos).toContain("next.repeat_rule = repeat");
    expect(detail).toContain(
      "validateTodoRepeat(\n      draft.repeat_rule,\n      draft.due_date,\n      nextParentId !== null,\n    )",
    );
  });

  it("智能视图包含今天/重要/计划/已完成，归档按钮排在已完成之后", () => {
    expect(page).toContain('className="todo-smart-views"');
    expect(page).toContain('case "today"');
    expect(page).toContain('case "important"');
    expect(page).toContain('case "planned"');
    expect(page).toContain('completed: "已完成"');
    expect(page).toContain(
      'className="secondary-button todo-archive-completed"',
    );
    expect(page.indexOf('completed: "已完成"')).toBeLessThan(
      page.indexOf('className="secondary-button todo-archive-completed"'),
    );
    expect(page).toContain("base.filter(isImportantTodo)");
    expect(page).toContain(
      "new Set(myDayItems.selected.map((item) => item.id))",
    );
    expect(page).toContain("matchesTodaySmartView(i, today, myDaySelectedIds)");
    expect(quadrants).toContain("isImportantTodo(parent)");
    expect(quadrants).not.toContain("priority >= 2");
  });

  it("日历 chip 可拖拽且格子接收 drop 改期", () => {
    expect(calendar).toMatch(
      /onMove:\s*\(\s*item: TodoItem,\s*day: string,?\s*\)\s*=>\s*void \| boolean \| Promise<void \| boolean>/,
    );
    expect(calendar).toContain("draggable");
    expect(calendar).toContain("onDrop=");
    expect(page).toContain("onMove={(item, day)");
  });
});

describe("清单列表无嵌套 li", () => {
  const page = todoPageSource;
  const archive = readFileSync(
    new URL("./TodoArchive.tsx", import.meta.url),
    "utf8",
  );

  it("分组容器用 div，只有 todo-row 是 li（避免非法嵌套）", () => {
    expect(page).toContain('<div key={parent.id} className="todo-group">');
    expect(page).not.toContain('<li key={parent.id} className="todo-group">');
    expect(page).toContain("<li");
    expect(page).toContain(
      'className={"todo-row" + (item.done ? " done" : "")}',
    );
    expect(archive).toContain('className="todo-row done todo-archive-row"');
  });

  it("双击条目行切换子项，过滤控件并在编辑时停用", () => {
    expect(page).toContain("onDoubleClick={");
    expect(page).toContain("onMouseDown={");
    expect(page).toContain("e.detail > 1");
    expect(page).toContain("canDoubleExpand");
    expect(page).toContain("canToggleTodoChildren(item, children, childView)");
    expect(page).toContain("isTodoRowDoubleClickTarget(e.target)");
    expect(page).toContain("toggleParent(item.id)");
    expect(page).toContain("e.preventDefault()"); // 双击标题不再选中文字
    // 控件上的双击仍归控件；忙碌/编辑中不能切换展开态。
    expect(page).toContain("if (busy) return;");
    expect(page).toContain("editingId !== item.id");
    expect(page).toContain("data-tip={expandLabel}"); // 提示只放在箭头上，不污染行内按钮
  });
});

describe("日期时间六框与穿透修复", () => {
  const df = readFileSync(new URL("./DateField.tsx", import.meta.url), "utf8");
  const dtf = readFileSync(
    new URL("./DateTimeFields.tsx", import.meta.url),
    "utf8",
  );
  const detail = todoDetailSource;
  const page = todoPageSource;
  const todosTs = readModuleSources(new URL("./todos.ts", import.meta.url));

  it("DateField 文本改动回写父 draft（修保存无提示）", () => {
    expect(df).toContain("onChange?.(normalized)");
  });

  it("六输入框：年月日时分秒 + 固定分隔符 + 时钟弹层", () => {
    for (const label of ["年", "月", "日", "时", "分", "秒"])
      expect(dtf).toContain('"' + label + '"');
    expect(dtf).toContain("aria-label={label}");
    expect(dtf).toContain('className="dt-sep"');
    expect(detail).toContain("<DateTimeFields");
  });

  it("弹层接管焦点陷阱并在选择/换面板后归还或迁移焦点", () => {
    expect(df).toContain('from "./modalFocus"');
    expect(df).toContain(
      "useFocusTrap(popRef, undefined, open && portalTarget !== null);",
    );
    expect(df).toContain("popup.contains(document.activeElement)");
    expect(df).toContain(".fg-datepicker-grid button.selected:not([disabled])");
    expect(df).toContain("trigRef.current?.focus();");

    expect(dtf).toContain('from "./modalFocus"');
    expect(dtf).toContain(
      "useFocusTrap(popRef, undefined, open !== null && host !== null);",
    );
    const resize = dtf.slice(
      dtf.indexOf('window.addEventListener("resize", place);'),
      dtf.indexOf('window.addEventListener("resize", place);') + 260,
    );
    expect(resize).toContain("}, [open]);");
    const selectDay = dtf.slice(
      dtf.indexOf("onSelectDay={(day) => {"),
      dtf.indexOf("onSelectDay={(day) => {") + 400,
    );
    expect(selectDay).toContain("setOpen(null);");
    expect(selectDay).toContain("activeTrig()?.focus();");
  });

  it("关闭用按压阶段吞掉同一次点击，快速连点触发按钮仍能关-开", () => {
    expect(dtf).toContain("closingPressRef.current = true");
    expect(dtf).toContain("closingPressRef.current = false");
    expect(dtf).not.toContain("closedAtRef");
    expect(dtf).not.toContain("Date.now()");
  });

  it("日期弹层翻月只更新视图，不改写已提交日期", () => {
    expect(dtf).toContain("<DateCalendarPanel");
    expect(dtf).toContain(
      "setViewMonth(shiftCalendarMonth(calendarView, delta))",
    );
    expect(dtf).not.toContain("const next = new Date(dateObj.getFullYear()");
  });

  it("详情 overlay portal 到 body（修穿透）", () => {
    expect(page).toContain("createPortal(");
    expect(page).toContain("document.body");
    expect(page).toContain('className="todo-detail-overlay"');
  });

  it("底部按钮右对齐 + 后端支持秒", () => {
    const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
    expect(css).toContain(
      ".todo-detail-actions { display: flex; align-items: center; justify-content: flex-end",
    );
    expect(todosTs).toContain("HH:MM:SS");
  });
});

describe("导出导入与快捷键接线", () => {
  const page = todoPageSource;
  const svc = readModuleSources(new URL("./service.ts", import.meta.url));
  const detail = todoDetailSource;
  const todoRs = readRustModule(
    new URL("../todo/src/todo.rs", import.meta.url),
  );
  const mainRs = readRustTree(new URL("../src-tauri/src/", import.meta.url));

  it("后端有导出/导入命令并注册", () => {
    expect(svc).toContain('invoke<string>("export_todos")');
    expect(svc).toContain('invoke<number>("import_todos"');
    expect(svc).toContain('invoke<TodoImportPreview>("preview_todo_import"');
    expect(svc).toContain('invoke<number>("restore_todos_snapshot")');
    expect(svc).not.toContain("importTodosFile");
    expect(mainRs).toContain("fn export_todos(");
    expect(mainRs).toContain("fn import_todos(");
    expect(mainRs).toContain("fn preview_todo_import(");
    expect(mainRs).toContain("fn restore_todos_snapshot(");
    expect(todoRs).toContain("pub fn export_json(");
    expect(todoRs).toContain("pub fn import_json(");
    expect(todoRs).toContain("pub fn import_json_with_snapshot(");
  });

  it("演示待办包含进展示例，便于查看导出层级", () => {
    expect(svc).toContain('text: "梳理完引言与相关工作"');
    expect(svc).toContain('text: "读完摘要，整理三条结论"');
    expect(svc).toContain('text: "复测吞吐与显存"');
  });

  it("进展与删除操作在演示模式有本地分支", () => {
    expect(svc).toContain(
      "item.progress.push({ at: localStamp(), text: trimmed })",
    );
    expect(svc).toContain(
      "item.progress[index] = { ...item.progress[index], text: trimmed }",
    );
    expect(svc).toContain("item.progress.splice(index, 1)");
    expect(svc).toContain("const before = items.length");
  });

  it("导出/导入按钮在设置页（待办提醒面板）", () => {
    const app = appSource;
    expect(app).toContain("service.exportTodosFile()");
    expect(app).toContain(".exportTodosMarkdown({ start, end })");
    expect(app).toContain("service.exportTodosMarkdown(null)");
    expect(app).toContain("service.readTodosImport()");
    expect(app).toContain("service.commitTodosImport(");
    expect(app).toContain("service.restoreTodosSnapshot()");
    expect(app).toContain("确认导入待办");
    expect(app).toContain("导出待办");
    expect(app).toContain("导出 Markdown");
    expect(app).toContain("导出 JSON");
    expect(app).toContain("导入 JSON");
    expect(app).toContain('ariaLabel="待办导出开始日期"');
    expect(app).toContain('ariaLabel="待办导出结束日期"');
    expect(page).not.toContain('aria-label="导出待办"');
  });

  it("详情面板有 Esc 关闭与上下导航快捷键", () => {
    expect(detail).toContain('window.addEventListener("keydown", onKey)');
    expect(detail).toContain('e.key === "Escape"');
    expect(detail).toContain('e.key === "ArrowUp"');
    expect(detail).toContain('e.key === "ArrowDown"');
  });

  it("排序注释不再声称 UI 从不排序", () => {
    expect(page).not.toContain("it never re-sorts");
    expect(page).not.toContain("the list only filters");
  });
});

describe("智能视图与排序同行", () => {
  const page = todoPageSource;
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("筛选在左、排序与新增在右，共用 todo-list-toolbar 一行", () => {
    const start = page.indexOf('className="todo-list-toolbar"');
    const end = page.indexOf(
      "{completedView && completedCount > 0 && (",
      start,
    );
    expect(end).toBeGreaterThan(start);
    const block = page.slice(start, end);
    expect(block).toContain('className="todo-smart-views"');
    expect(block).toContain('ariaLabel="排序方式"');
    expect(block).toContain("todo-create-open");
    expect(block.indexOf("todo-smart-views")).toBeLessThan(
      block.indexOf("排序方式"),
    );
    expect(block.indexOf("排序方式")).toBeLessThan(
      block.indexOf("todo-create-open"),
    );
    expect(styles).toContain(".todo-list-toolbar {");
    expect(
      styles.slice(
        styles.indexOf(".todo-list-toolbar {"),
        styles.indexOf(".todo-list-toolbar {") + 200,
      ),
    ).toContain("justify-content: space-between");
  });
});

describe("清单页签紧凑布局", () => {
  const page = todoPageSource;
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("紧凑样式只作用于 todo-list-tab", () => {
    expect(page).toContain('className="todo-list-tab"');
    expect(styles).toContain(".todo-list-tab .todo-row { min-height: 34px");
    expect(styles).toContain(
      ".todo-list-tab .todo-list-toolbar { margin-bottom: 10px",
    );
  });
});

describe("竞品深挖五项接线", () => {
  const page = todoPageSource;
  const detail = todoDetailSource;
  const types = readFileSync(new URL("./types.ts", import.meta.url), "utf8");
  const todos = readModuleSources(new URL("./todos.ts", import.meta.url));
  const quadrants = readFileSync(
    new URL("./TodoQuadrants.tsx", import.meta.url),
    "utf8",
  );

  it("v4 字段：时长与任务级提醒贯穿类型与详情补丁", () => {
    expect(types).toContain("duration_minutes: number | null");
    expect(types).toContain("reminder_lead_seconds: number | null");
    expect(todos).toContain("next.duration_minutes = duration");
    expect(detail).toContain("leadDraftFor(item.reminder_lead_seconds)");
    expect(todos).toContain(
      "const lead = leadToSeconds(draft.lead, draft.lead_unit);",
    );
    expect(todos).toContain("next.reminder_lead_seconds = lead");
  });

  it("四象限视图存在且接到主导航", () => {
    expect(page).toContain('key: "quadrants"');
    expect(page).toContain("<TodoQuadrants");
    expect(quadrants).toContain('"do"');
    expect(quadrants).toContain('"plan"');
  });

  it("排序切换与详情前后导航接线", () => {
    expect(page).toContain('sortBy === "date"');
    expect(page).toContain('ariaLabel="排序方式"');
    expect(detail).toContain('aria-label="上一个待办"');
    expect(detail).toContain('aria-label="下一个待办"');
    expect(page).toContain("onNavigate={(delta)");
  });

  it("清单页本地快速添加在保存前展示字段解析", () => {
    expect(page).toContain('from "./quickAdd"');
    expect(page).toContain("parseQuickAdd(draft)");
    expect(page).toContain("quickAddToTodoInput(quickAdd.patch)");
    expect(page).toContain('aria-describedby="todo-quick-add-hint"');
    expect(page).toContain("todo-quick-hint");
  });

  it("清单页保存筛选只写入本地视图设置", () => {
    expect(page).toContain('from "./savedFilters"');
    expect(page).toContain("TODO_FILTER_KEY");
    expect(page).toContain("parseSavedFilters(localStorage.getItem");
    expect(page).toContain("matchesSavedFilter(activeFilter");
    expect(page).toContain('ariaLabel="保存的筛选"');
    expect(page).toContain('aria-label="新建保存筛选"');
  });
});

describe("清单页键盘快捷键", () => {
  const page = todoPageSource;

  it("焦点在可编辑控件或弹窗时让位", () => {
    expect(page).toContain('window.addEventListener("keydown", onKey)');
    expect(page).toContain("isContentEditable");
    expect(page).toContain(
      "input, textarea, select, dialog, [role='dialog'], [contenteditable]",
    );
    expect(page).toContain("e.defaultPrevented");
    expect(page).toContain("if (detail || dialog) return;");
  });

  it("A 新增、/ 搜索、J/K 切换、0 清除筛选", () => {
    expect(page).toContain('data-tip="快捷键：A"');
    expect(page).toContain('data-tip="快捷键：/"');
    expect(page).toContain('e.key === "a" || e.key === "A"');
    expect(page).toContain('e.key === "/"');
    expect(page).toContain('e.key === "j" || e.key === "J"');
    expect(page).toContain('e.key === "k" || e.key === "K"');
    expect(page).toContain('e.key === "0"');
  });
});

describe("日期工具按钮无内框", () => {
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("三个图标只有外层日期框，按钮无边框/背景/焦点轮廓", () => {
    const start = styles.indexOf(".fg-datefield-tools button,");
    const block = styles.slice(
      start,
      styles.indexOf(".todo-detail-actions", start),
    );
    expect(block).toContain("border: 0");
    expect(block).toContain("background: transparent");
    expect(block).toContain("box-shadow: none");
    expect(block).toContain("outline: none");
    expect(block).not.toMatch(/button:hover[^}]*background: (?!transparent)/);
  });
});

describe("日期快捷图标统一排列", () => {
  const dateField = readFileSync(
    new URL("./DateField.tsx", import.meta.url),
    "utf8",
  );
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("actions 存在时日历图标和两个快捷图标同排", () => {
    expect(dateField).toContain('className="fg-datefield-tools"');
    const i = styles.indexOf(".fg-datefield-tools button,");
    const block = styles.slice(i, i + 500);
    expect(block).toContain("width: 28px; height: 28px");
    expect(block).toContain("align-items: center");
    expect(block).toContain("justify-content: center");
  });
});

describe("详情操作按钮文字居中", () => {
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("三个操作按钮统一 inline-flex 居中且等高", () => {
    const i = styles.indexOf(".todo-detail-actions .primary-button");
    const block = styles.slice(i, i + 450);
    expect(block).toContain("display: inline-flex");
    expect(block).toContain("align-items: center");
    expect(block).toContain("justify-content: center");
    expect(block).toContain("height: 34px");
    expect(block).toContain("line-height: 1");
  });
});

describe("截止日期快捷按钮", () => {
  const detail = todoDetailSource;
  const dateField = fs.readFileSync(
    new URL("./DateField.tsx", import.meta.url),
    "utf8",
  );

  it("填充今日/清空按钮写入 draft 且清空同步 DateField", () => {
    expect(detail).toContain('aria-label="填充今日"');
    expect(detail).toContain('aria-label="清空截止日期"');
    expect(detail).toContain("due_date: todayKeyOf(new Date())");
    expect(detail).toContain('due_date: "", due_time: ""');
    expect(dateField).toContain("resetKey");
    expect(dateField).toContain('(actions ? " has-actions" : "")');
    const styles = readFileSync(
      new URL("./styles.css", import.meta.url),
      "utf8",
    );
    const start = styles.indexOf(".todo-due-actions button");
    const block = styles.slice(start, start + 500);
    expect(block).toContain("border: 0");
    expect(block).toContain("background: transparent");
  });
});

describe("进展支持修改", () => {
  const detail = todoDetailSource;
  const service = readModuleSources(new URL("./service.ts", import.meta.url));

  it("点击文本内联编辑，回车保存、Esc 取消", () => {
    expect(detail).toContain("editingProgressIndex");
    expect(detail).toContain('data-tip="点击修改进展"');
    expect(detail).toContain('aria-label="保存进展修改"');
    expect(service).toContain("update_todo_progress");
  });
});

describe("详情页为顶部四页签结构", () => {
  const detail = todoDetailSource;
  const fields = readFileSync(
    new URL("./TodoDetailFieldsTab.tsx", import.meta.url),
    "utf8",
  );

  it("页签条在编辑字段之前，且四个页签切换整块内容", () => {
    const tabStrip = detail.indexOf(
      'className="settings-tabs todo-detail-tabs"',
    );
    const titleField = detail.indexOf("<span>标题</span>");
    expect(tabStrip).toBeGreaterThan(-1);
    expect(titleField).toBeGreaterThan(tabStrip);
    expect(detail).toContain('tab === "detail"');
    expect(detail).toContain('tab === "subs"');
    expect(detail).toContain('tab === "progress"');
    expect(detail).toContain('tab === "meetings"');
    expect(detail).toContain("关联会议");
    expect(detail).toContain("详情");
  });

  it("建于/完成于一行只在详情页签显示", () => {
    expect(detail).toContain("todo-detail-meta");
    const meta = fields.indexOf('<div className="todo-detail-meta">');
    const detailClose = fields.indexOf("</>", meta);
    expect(meta).toBeGreaterThan(-1);
    expect(detailClose).toBeGreaterThan(meta);
    const detailBranch = detail.indexOf('{tab === "detail" && (');
    const subsBranch = detail.indexOf('{tab === "subs" ? (');
    expect(detailBranch).toBeGreaterThan(-1);
    expect(subsBranch).toBeGreaterThan(detailBranch);
    expect(detail.slice(detailBranch, subsBranch)).toContain(
      "<TodoDetailFieldsTab",
    );
  });

  it("progress 列表只在进展页签渲染，不会漏到详情页", () => {
    expect(detail).toContain(') : tab === "progress" ? (');
    expect(detail).toContain(") : null}");
  });

  it("保存/完成/删除按钮只在详情页签显示", () => {
    const actions = fields.indexOf('className="todo-detail-actions"');
    const detailClose = fields.indexOf("</>", actions);
    expect(actions).toBeGreaterThan(-1);
    expect(detailClose).toBeGreaterThan(actions);
    const detailBranch = detail.indexOf('{tab === "detail" && (');
    const subsBranch = detail.indexOf('{tab === "subs" ? (');
    expect(detailBranch).toBeGreaterThan(-1);
    expect(detailBranch).toBeLessThan(subsBranch);
    expect(detail.slice(detailBranch, subsBranch)).toContain(
      "<TodoDetailFieldsTab",
    );
  });
});

describe("行内有独立详情图标", () => {
  const page = todoPageSource;

  it("详情/标题编辑/删除各自有独立按钮", () => {
    expect(page).toContain('aria-label="打开详情"');
    expect(page).toContain("<PanelRightOpen size={13} />");
    expect(page).toContain('aria-label="编辑标题"');
    expect(page).toContain('aria-label="删除待办"');
  });
});

describe("归档项显示子项数", () => {
  const archive = readFileSync(
    new URL("./TodoArchive.tsx", import.meta.url),
    "utf8",
  );

  it("归档父项旁标出子项数量，且随行内 flex 排布", () => {
    expect(archive).toContain("childCountById");
    expect(archive).toContain('className="todo-child-count"');
    expect(archive).toContain("{childCount} 个子项");
  });
});

describe("有子项删除需确认", () => {
  const page = todoPageSource;

  it("删除守卫检查子项，确认框只在有子项时弹出", () => {
    expect(page).toContain("candidate.parent_id === item.id");
    expect(page).toContain('setDialog({ kind: "delete", id: item.id })');
    expect(page).toContain('title="删除待办？"');
    expect(page).toContain("删除会同时删除所有子项");
    expect(page).toContain("onDelete={deleteItem}");
  });
});

describe("进展按钮进入进展页签且倒序", () => {
  const page = todoPageSource;
  const detail = todoDetailSource;

  it("N 条进展按钮把初始页签设为 progress", () => {
    expect(page).toContain('openDetail(item.id, "progress")');
    expect(page).toContain("initialTab={detailTab}");
    expect(detail).toMatch(
      /useState<"detail" \| "subs" \| "progress" \| "meetings">\(\s*initialTab,?\s*\)/,
    );
  });

  it("进展列表按时间倒序（reverse 后仍保留原 index）", () => {
    expect(detail).toContain(".map((entry, index) => ({ entry, index }))");
    expect(detail).toContain(".reverse()");
  });
});

describe("详情头部父项布局与无角三角", () => {
  const detail = todoDetailSource;
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

  it("父项跳转和标题同一行、位于关闭按钮之前", () => {
    const wrap = detail.indexOf('className="todo-detail-title-wrap"');
    const parent = detail.indexOf('className="todo-parent-link"');
    const close = detail.indexOf('aria-label="关闭详情"');
    expect(wrap).toBeGreaterThan(-1);
    expect(parent).toBeGreaterThan(wrap);
    expect(parent).toBeLessThan(close);
    expect(styles).toContain(".todo-detail-title-wrap { display: flex");
  });

  it("footer 不再有装饰性 ChevronDown", () => {
    expect(detail).not.toContain("ChevronDown");
    expect(styles).not.toContain(".todo-detail-meta svg");
  });
});

describe("子项详情显示父项并可跳转", () => {
  const detail = todoDetailSource;
  const page = todoPageSource;

  it("详情接收 parent 并提供跳转回调", () => {
    expect(detail).toContain("parent: TodoItem | null");
    expect(detail).toContain("onOpenParent: (parent: TodoItem) => void");
    expect(detail).toContain("属于");
  });

  it("子项可打开、编辑并通过手柄拖动排序", () => {
    expect(detail).toContain("onOpenChild: (child: TodoItem) => void");
    expect(detail).toContain('aria-label="编辑子项"');
    expect(detail).toContain("reorderTodoChildren");
    expect(detail).toContain('aria-label="拖动子项排序"');
    expect(detail).toContain("draggable={false}");
    expect(detail).toContain("GripVertical");
    expect(detail).toContain(
      "onPointerDown={(e) => onDragHandlePointerDown(e, child.id)}",
    );
    expect(detail).toContain(
      'window.addEventListener("pointermove", onMove, { passive: false })',
    );
    expect(detail).toContain('window.addEventListener("pointerup", onUp)');
    expect(detail).toContain(
      'window.addEventListener("pointercancel", onCancel)',
    );
    expect(detail).toMatch(
      /const onCancel = \(event: PointerEvent\) => \{[\s\S]{0,200}?finishDrag\(\);/,
    );
    expect(detail).toContain('from "./reorderGesture"');
    expect(detail).toContain("list.setPointerCapture(event.pointerId)");
    expect(detail).toContain("data-todo-id={child.id}");
    expect(detail).not.toContain('aria-label="上移子项"');
    expect(detail).not.toContain('aria-label="下移子项"');
    expect(detail).not.toContain('aria-label="全部标记完成"');
  });

  it("页面按 parent_id 查父项并把跳转接到 openDetail", () => {
    expect(page).toMatch(/byId\.get\(detail\.parent_id\)/);
    expect(page).toContain("onOpenParent={(next) => openDetail(next.id)}");
  });
});

describe("待办日历的回到当前窗口按钮", () => {
  const calendar = readFileSync(
    new URL("./TodoCalendar.tsx", import.meta.url),
    "utf8",
  );

  it("文案跟着尺度走：今天 / 本周 / 本月", () => {
    // The button always jumps the anchor to today; what changes is the wording,
    // because in week/month the visible window is a range, not a single day.
    expect(calendar).toContain('"回到今天"');
    expect(calendar).toContain('"回到本周"');
    expect(calendar).toContain('"回到本月"');
    // The button must not be hidden behind a scale guard again.
    expect(calendar).not.toMatch(/scale === "day" && \([\s\S]{0,120}回到今天/);
  });
});

describe("自定义日期选择器", () => {
  it("弹层挂到定位宿主，不会被 body 层遮罩盖住", () => {
    // A native <dialog> is only one kind of host: a React overlay is a plain
    // <div role="dialog">, so the host must also be found by an explicit
    // [data-popup-host] marker. Matching on the element type alone left
    // `pos` null and the calendar rendered at the window corner.
    expect(source).toContain('"dialog, [data-popup-host]"');
    expect(source).toContain("document.body,");
    expect(source).toContain("createPortal(grid, portalTarget)");
    expect(source).toContain("box.left - host.left - originX");
    expect(source).toContain("hostEl.clientWidth - 268");
    expect(source).toContain(
      "const pop = popRef.current?.getBoundingClientRect();",
    );
    expect(source).toContain("const gridH = pop?.height ?? 280;");
    // Absolute children anchor to the padding box and scroll with content.
    expect(source).toContain("hostEl.clientLeft - hostEl.scrollLeft");
    expect(source).toContain("hostEl.clientTop - hostEl.scrollTop");
    // No positioned host must still place the popup, never fall back to 0,0.
    expect(source).not.toContain("if (!box || !host) return;");
    expect(source).toContain("useLayoutEffect(() => {");
    expect(source).toContain("if (open && portalTarget) place();");
    expect(source).toContain(
      "}, [open, portalTarget, view.y, view.m, panel]);",
    );
    expect(source).toContain('aria-label="选择年份"');
    expect(source).toContain('aria-label="选择月份"');
    expect(source).toContain('className="fg-datepicker-nav"');
    expect(source).toContain(
      'className="fg-datepicker-grid fg-datepicker-months"',
    );
    expect(source).toContain(
      'className="fg-datepicker-grid fg-datepicker-years"',
    );
    expect(source).toContain('setPanel("month")');
    expect(source).toContain('setPanel("day")');
  });
  it("弹层相对对话框绝对定位并有独立表面", () => {
    const rule = styles.match(/\.fg-datepicker\s*\{([^}]+)\}/)?.[1] ?? "";
    expect(rule).toContain("position: absolute");
    expect(rule).toContain("z-index: 2147483647");
    expect(rule).toContain("background: var(--tooltip)");
    expect(rule).toContain("border: 1px solid var(--glass-edge)");
    const dialog = styles.match(/\.dialog\s*\{([^}]*)\}/g) ?? [];
    expect(dialog.some((rule) => rule.includes("overflow: visible"))).toBe(
      true,
    );
    const dayRule =
      styles.match(/\.fg-datepicker-grid button\s*\{([^}]+)\}/)?.[1] ?? "";
    expect(dayRule).toContain("display: grid");
    expect(dayRule).toContain("place-items: center");
    expect(dayRule).toContain("border: 1px solid transparent");
    const selected =
      styles.match(
        /\.fg-datepicker-grid button\.selected\s*\{([^}]+)\}/,
      )?.[1] ?? "";
    expect(selected).toContain("color: var(--accent-blue)");
    expect(selected).toContain("border-color: var(--accent-blue)");
    expect(selected).toContain("background: transparent");
    expect(selected).not.toContain("background: var(--primary-bg)");
    expect(source).toContain(
      'style={{ gridTemplateColumns: "repeat(4, 1fr)" }}',
    );
    expect(styles).toContain(
      ".fg-datepicker .fg-datepicker-grid.fg-datepicker-months",
    );
    expect(styles).toContain(
      ".fg-datepicker .fg-datepicker-grid.fg-datepicker-years",
    );
    expect(
      styles.indexOf(".fg-datepicker .fg-datepicker-grid.fg-datepicker-months"),
    ).toBeGreaterThan(styles.indexOf(".fg-datepicker-grid {"));
    expect(styles).toContain("white-space: nowrap");
  });
  it("日期字段可输入编辑，日历按钮仍可展开并回写隐藏表单字段", () => {
    expect(source).toContain('type="text"');
    expect(source).toContain('inputMode="numeric"');
    expect(source).toContain('placeholder="YYYY-MM-DD"');
    expect(source).toContain("onChange={(e) => commitText(e.target.value)}");
    expect(source).toContain("fg-datefield-calendar");
    expect(source).toContain("onClick={() => setOpen((v) => !v)}");
    expect(source).toContain(
      '<input type="hidden" name={name} value={picked} />',
    );
    expect(source).toContain("const next = viewISO(day);");
    // 点击日历里的日期也是提交，必须回写父组件 draft（否则只改内部显示）。
    expect(source).toContain("setPicked(next);");
    expect(source).toContain("setOpen(false);");
    expect(source).toMatch(
      /setOpen\(false\);[\s\S]{0,320}?onChange\?\.\(next\);/,
    );
  });
});
