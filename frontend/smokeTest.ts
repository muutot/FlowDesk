import { invoke } from "@tauri-apps/api/core";
import * as service from "./service";
import type { TodoItem } from "./types";
import {
  buildQuickCaptureInput,
  createQuickCaptureDraft,
} from "./quickCapture";

export async function runDesktopSmokeTest(today: string): Promise<void> {
  try {
    if (!(await invoke<boolean>("is_smoke_test"))) return;
    const status = await service.getStatus(false);
    const resumed = await service.pause(false, false);
    const paused = await service.pause(true, false);
    const report = await service.getReport(today, today, false);
    await invoke("flush_data");
    const backup = await invoke<string>("export_data");
    const archive = JSON.parse(backup);
    await invoke("import_data", { text: backup });
    const after = await service.getReport(today, today, false);
    const interactions = await invoke<{ ok: boolean }>("smoke_desktop_actions");
    // Network traffic round trip: daily report, adapter selection and the
    // live event subscription all go through the real IPC surface.
    const network = await service.getNetworkReport(today, today, false);
    const networkSelection = await service.setNetworkSelection("auto", null);
    const networkBudgetSaved = await service.setNetworkBudget({
      enabled: true,
      limit_bytes: 10 * 1024 ** 3,
      cycle_start_day: 5,
      basis: "download",
      forecast_mode: "rolling7",
    });
    const networkBudgetReset = await service.resetNetworkBudgetAlerts();
    await service.setNetworkLive(true);
    await service.setNetworkLive(false);
    const networkAfter = await service.getNetworkReport(today, today, false);
    const networkBudgetRestored = await service.setNetworkBudget({
      enabled: false,
      limit_bytes: 0,
      cycle_start_day: 1,
      basis: "total",
      forecast_mode: "off",
    });
    const networkBudgetOk =
      network.budget.enabled === false &&
      networkAfter.budget.enabled === true &&
      networkBudgetSaved.enabled === true &&
      networkBudgetSaved.limit_bytes === 10 * 1024 ** 3 &&
      networkBudgetSaved.cycle_start_day === 5 &&
      networkBudgetSaved.basis === "download" &&
      networkBudgetSaved.forecast_mode === "rolling7" &&
      Array.isArray(networkBudgetSaved.triggered) &&
      networkAfter.budget.cycle_start_day === 5 &&
      networkBudgetReset.triggered.length === 0 &&
      networkBudgetRestored.enabled === false &&
      networkBudgetRestored.cycle_start_day === 1 &&
      networkBudgetRestored.basis === "total" &&
      networkBudgetRestored.forecast_mode === "off";
    // Tray click preferences round trip over IPC and are restored so the
    // isolated smoke-test data directory keeps its original values.
    const trayBefore = await service.getTraySettings();
    const trayToggled = await service.setTraySettings(
      !trayBefore.single_click_overview,
      !trayBefore.double_click_main,
    );
    const trayRestored = await service.setTraySettings(
      trayBefore.single_click_overview,
      trayBefore.double_click_main,
    );
    const trayOk =
      trayToggled.single_click_overview === !trayBefore.single_click_overview &&
      trayToggled.double_click_main === !trayBefore.double_click_main &&
      trayRestored.single_click_overview === trayBefore.single_click_overview &&
      trayRestored.double_click_main === trayBefore.double_click_main;
    // Global quick-capture settings round trip over IPC: disabling drops the
    // registration without an error, an invalid hotkey is rejected without
    // changing the saved state, and the original settings are restored.
    const quickCaptureBefore = await service.getQuickCaptureStatus();
    const quickCaptureDisabled = await service.setQuickCaptureSettings(
      false,
      quickCaptureBefore.shortcut,
    );
    let quickCaptureInvalidRejected = false;
    try {
      await service.setQuickCaptureSettings(true, "A");
    } catch {
      quickCaptureInvalidRejected = true;
    }
    const quickCaptureAfterInvalid = await service.getQuickCaptureStatus();
    const quickCaptureRestored = await service.setQuickCaptureSettings(
      quickCaptureBefore.enabled,
      quickCaptureBefore.shortcut,
    );
    const quickCaptureSettingsOk =
      quickCaptureDisabled.enabled === false &&
      quickCaptureDisabled.registered === false &&
      quickCaptureDisabled.error === null &&
      quickCaptureInvalidRejected &&
      quickCaptureAfterInvalid.enabled === false &&
      quickCaptureAfterInvalid.shortcut === quickCaptureDisabled.shortcut &&
      quickCaptureRestored.enabled === quickCaptureBefore.enabled &&
      quickCaptureRestored.shortcut === quickCaptureBefore.shortcut;
    // Collapsed quick capture saves the title literally over real IPC.
    const literalInput = buildQuickCaptureInput({
      ...createQuickCaptureDraft(),
      title: "明天 15:00 !高 #快速捕获",
    });
    const quickCaptureLiteral = literalInput
      ? await service.createTodo(literalInput)
      : null;
    const quickCaptureLiteralOk =
      quickCaptureLiteral !== null &&
      quickCaptureLiteral.title === "明天 15:00 !高 #快速捕获" &&
      quickCaptureLiteral.due_date === null &&
      quickCaptureLiteral.planned_date === null &&
      quickCaptureLiteral.priority === 0 &&
      quickCaptureLiteral.parent_id === null;
    if (quickCaptureLiteral) await service.deleteTodo(quickCaptureLiteral.id);
    const quickCaptureOk = quickCaptureSettingsOk && quickCaptureLiteralOk;
    // Opt-in break reminder round trip over IPC: default off, invalid values
    // rejected without mutation, rest start/stop, and restoration so the
    // isolated smoke data directory keeps its original settings.
    const breakBefore = await service.getBreakReminderSettings();
    const breakStatusBefore = await service.getBreakReminderStatus();
    const breakSaved = await service.setBreakReminderSettings({
      enabled: true,
      workMinutes: 45,
      breakMinutes: 10,
      idleResetSeconds: 600,
      suppressDuringTaskSession: true,
    });
    let breakInvalidRejected = false;
    try {
      await service.setBreakReminderSettings({
        ...breakSaved,
        workMinutes: 1,
      });
    } catch {
      breakInvalidRejected = true;
    }
    const breakAfterInvalid = await service.getBreakReminderSettings();
    const breakStatusEnabled = await service.getBreakReminderStatus();
    const breakRestStarted = await service.startBreakRest();
    const breakRestEnded = await service.endBreakRest();
    const breakRestored = await service.setBreakReminderSettings(breakBefore);
    const breakStatusRestored = await service.getBreakReminderStatus();
    const breakOk =
      breakBefore.enabled === false &&
      breakStatusBefore.enabled === false &&
      breakSaved.enabled === true &&
      breakSaved.workMinutes === 45 &&
      breakSaved.breakMinutes === 10 &&
      breakSaved.idleResetSeconds === 600 &&
      breakSaved.suppressDuringTaskSession === true &&
      breakInvalidRejected &&
      breakAfterInvalid.workMinutes === 45 &&
      breakStatusEnabled.enabled === true &&
      breakStatusEnabled.workMinutes === 45 &&
      breakRestStarted.resting === true &&
      breakRestStarted.todayBreaks >= 1 &&
      breakRestEnded.resting === false &&
      breakRestored.enabled === breakBefore.enabled &&
      breakStatusRestored.enabled === false &&
      breakStatusRestored.resting === false;
    // Privacy ignore list round trip over IPC: normalization, invalid-list
    // rejection without mutating the saved list, and restoring the original.
    const privacyBefore = await service.getPrivacySettings();
    const privacySaved = await service.setIgnoredApps([
      "  Smoke.EXE ",
      "code.exe",
    ]);
    const privacySavedIds = privacySaved.ignored_apps;
    let privacyInvalidRejected = false;
    try {
      await service.setIgnoredApps(["*.exe"]);
    } catch {
      privacyInvalidRejected = true;
    }
    const privacyAfterInvalid = await service.getPrivacySettings();
    const observedApps = await service.listObservedApps();
    const privacyRestored = await service.setIgnoredApps(
      privacyBefore.ignored_apps,
    );
    const privacyOk =
      privacySavedIds.includes("Smoke.EXE") &&
      privacySavedIds.includes("code.exe") &&
      privacySavedIds.every((app) => !app.includes("\\")) &&
      privacyInvalidRejected &&
      privacyAfterInvalid.ignored_apps.join("\n") ===
        privacySavedIds.join("\n") &&
      Array.isArray(observedApps) &&
      observedApps.every((app) => typeof app === "string") &&
      privacyRestored.ignored_apps.join("\n") ===
        privacyBefore.ignored_apps.join("\n");
    // To-do round trip: the store is the only feature that writes its own
    // JSON file, so the smoke run proves create -> list -> toggle -> rename
    // -> delete -> clear against the real IPC surface, not just a unit
    // test of the store.
    const createdFirst = await service.createTodo({ title: "  写周报  " });
    const createdSecond = await service.createTodo({
      title: "写完的",
      due_date: "2026-12-10",
      priority: 3,
      tags: ["工作"],
    });
    const patched = await service.updateTodo(createdFirst.id, {
      notes: "备注内容",
      due_date: "2026-12-11",
      planned_date: "2026-12-09",
    });
    // 加入今天 records a planned calendar day on the item itself: list_planned
    // returns planned rows, clearing removes the row, and the plan survives the
    // export/import round-trip below.
    const plannedAfterSet = await service.listPlannedTodos();
    const plannedCleared = await service.updateTodo(createdFirst.id, {
      planned_date: null,
    });
    const plannedAfterClear = await service.listPlannedTodos();
    const plannedRestored = await service.updateTodo(createdFirst.id, {
      planned_date: "2026-12-09",
    });
    const withProgress = await service.addTodoProgress(
      createdFirst.id,
      "写完一半",
    );
    const childDone = await service.setTodoDone(createdSecond.id, true);
    const cascadedParent = await service.createTodo({
      title: "父项",
      due_date: "2026-12-12",
      // New items default to manual completion; the auto-completion cascade
      // below needs the explicit opt-out.
      manual_complete: false,
    });
    const childA = await service.createTodo({
      title: "子项 A",
      parent_id: cascadedParent.id,
    });
    const childB = await service.createTodo({
      title: "子项 B",
      parent_id: cascadedParent.id,
    });
    // A third level proves nested subtasks round-trip over real IPC too.
    const grandchild = await service.createTodo({
      title: "孙项",
      parent_id: childA.id,
    });
    // One child done is not enough: the parent must stay open until the
    // last one closes, then close itself; finishing child A also closes
    // its grandchild on the way down.
    const partial = await service.setTodoDone(childB.id, true);
    const parentOnPartial = (await service.listTodos()).find(
      (item) => item.id === cascadedParent.id,
    );
    const finalStep = await service.setTodoDone(childA.id, true);
    // Completing is not archiving: finished rows wait in the completed
    // list until the explicit archive action moves them.
    const parentAfterCascade = (await service.listCompletedTodos()).find(
      (item) => item.id === cascadedParent.id,
    );
    const grandchildAfterCascade = (await service.listCompletedTodos()).find(
      (item) => item.id === grandchild.id,
    );
    // Summary and family-closure lookups back the completed/archive views,
    // progress counters and meeting links without loading every row.
    const summaryAfterCascade = await service.getTodoSummary();
    const archivedByAction = await service.archiveCompletedTodos();
    const archivedAfterAction = await service.listArchivedTodos();
    const completedAfterAction = await service.listCompletedTodos();
    const resolvedAfterCascade = await service.getTodoSubtrees([grandchild.id]);
    // A parent with manual completion stays open after its last child
    // finishes and only closes when clicked itself; the switch also
    // round-trips through create_todo and update_todo.
    const manualParent = await service.createTodo({
      title: "手动父项",
      manual_complete: true,
    });
    const manualChild = await service.createTodo({
      title: "手动子项",
      parent_id: manualParent.id,
    });
    const manualChildDone = await service.setTodoDone(manualChild.id, true);
    const manualParentAfterChild = (await service.listTodos()).find(
      (item) => item.id === manualParent.id,
    );
    const manualParentDone = await service.setTodoDone(manualParent.id, true);
    const manualParentAfterClick = (await service.listCompletedTodos()).find(
      (item) => item.id === manualParent.id,
    );
    const removedManual = await service.deleteTodo(manualParent.id);
    const switchItem = await service.createTodo({ title: "开关待办" });
    const switchCleared = await service.updateTodo(switchItem.id, {
      manual_complete: false,
    });
    const switchUpdated = await service.updateTodo(switchItem.id, {
      manual_complete: true,
    });
    const removedSwitch = await service.deleteTodo(switchItem.id);
    const removedWithParent = await service.deleteTodo(cascadedParent.id);
    const afterDelete = await service.listTodos();
    const archivedAfterDelete = await service.listArchivedTodos();
    const completedAfterDelete = await service.listCompletedTodos();
    const clearCandidate = await service.createTodo({
      title: "清空已完成候选",
    });
    await service.setTodoDone(clearCandidate.id, true);
    const cleared = await service.clearDoneTodos();
    const afterClear = await service.listTodos();
    const completedAfterClear = await service.listCompletedTodos();
    const archivedAfterClear = await service.listArchivedTodos();
    // Archive management round-trips unarchive, re-archive and clear.
    const unarchived = await service.setTodoArchived(createdSecond.id, false);
    const archivedAfterUnarchive = await service.listArchivedTodos();
    const completedAfterUnarchive = await service.listCompletedTodos();
    const archivedAgain = await service.archiveCompletedTodos();
    const clearedArchived = await service.clearArchivedTodos();
    const archivedAfterClearArchived = await service.listArchivedTodos();
    // Child order, reparent, import snapshot and archive snapshot all
    // round-trip through the real IPC surface too.
    const reorderParent = await service.createTodo({
      title: "重排父项",
      due_date: "2026-12-13",
    });
    const reorderA = await service.createTodo({
      title: "重排 A",
      parent_id: reorderParent.id,
    });
    const reorderB = await service.createTodo({
      title: "重排 B",
      parent_id: reorderParent.id,
    });
    const reorderC = await service.createTodo({
      title: "重排 C",
      parent_id: reorderParent.id,
    });
    const reorderExpected = [reorderC.id, reorderA.id, reorderB.id];
    const reordered = await invoke<TodoItem[]>("reorder_todo_children", {
      parentId: reorderParent.id,
      orderedIds: reorderExpected,
    });
    const reorderedIds = (await service.listTodos())
      .filter((item) => item.parent_id === reorderParent.id)
      .map((item) => item.id);
    const reorderOk =
      reordered.length === 3 &&
      reordered.every(
        (item, index) =>
          item.id === reorderExpected[index] && item.sort_order === index,
      ) &&
      reorderedIds.join(",") === reorderExpected.join(",");
    const reorderGrandchild = await service.createTodo({
      title: "重排孙项",
      parent_id: reorderA.id,
    });
    const reparentTarget = await service.createTodo({
      title: "重挂目标",
    });
    const reparented = await invoke<TodoItem>("update_todo", {
      id: reorderA.id,
      patch: { parent_id: reparentTarget.id },
    });
    const reparentedSubtrees = await service.getTodoSubtrees([
      reorderGrandchild.id,
    ]);
    const reparentedParent = reparentedSubtrees.find(
      (item) => item.id === reparentTarget.id,
    );
    const reparentedA = reparentedSubtrees.find(
      (item) => item.id === reorderA.id,
    );
    const reparentedGrandchild = reparentedSubtrees.find(
      (item) => item.id === reorderGrandchild.id,
    );
    const reparentDepth =
      reparentedGrandchild?.parent_id === reorderA.id &&
      reparentedA?.parent_id === reparentTarget.id &&
      reparentedParent?.parent_id === null
        ? 3
        : 0;
    const reparentOk =
      reparented.parent_id === reparentTarget.id &&
      reparentDepth === 3 &&
      !reparentedSubtrees.some((item) => item.id === reorderParent.id);
    const beforeImport = await service.listAllTodos();
    const exportedTodos = await invoke<string>("export_todos");
    const importPreview = await invoke<service.TodoImportPreview>(
      "preview_todo_import",
      { text: exportedTodos },
    );
    const importedTodoCount = await invoke<number>("import_todos", {
      text: exportedTodos,
    });
    const restoredImportCount = await invoke<number>("restore_todos_snapshot");
    const afterImportRestore = await service.listAllTodos();
    const beforeImportIds = beforeImport
      .map((item) => item.id)
      .sort()
      .join(",");
    const afterImportRestoreIds = afterImportRestore
      .map((item) => item.id)
      .sort()
      .join(",");
    const importOk =
      importPreview.version >= 1 &&
      importPreview.total === beforeImport.length &&
      importPreview.top_level + importPreview.children ===
        importPreview.total &&
      importedTodoCount === importPreview.total &&
      restoredImportCount === beforeImport.length &&
      afterImportRestore.length === beforeImport.length &&
      afterImportRestoreIds === beforeImportIds &&
      afterImportRestore.some(
        (item) =>
          item.id === createdFirst.id && item.planned_date === "2026-12-09",
      );
    const archiveCandidate = await service.createTodo({
      title: "归档快照候选",
    });
    await service.setTodoDone(archiveCandidate.id, true);
    await service.setTodoArchived(archiveCandidate.id, true);
    const beforeArchiveClear = await service.listAllTodos();
    const archiveSnapshotCount = beforeArchiveClear.length;
    const archivedBeforeSnapshotClear = (await service.listArchivedTodos())
      .length;
    const clearedArchivedWithSnapshot = await invoke<number>(
      "clear_archived_todos_with_snapshot",
    );
    const archivedAfterSnapshotClear = await service.listArchivedTodos();
    const restoredArchiveCount = await invoke<number>("restore_todos_snapshot");
    const afterArchiveRestore = await service.listAllTodos();
    const archiveSnapshotOk =
      archivedBeforeSnapshotClear > 0 &&
      clearedArchivedWithSnapshot === archivedBeforeSnapshotClear &&
      archivedAfterSnapshotClear.length === 0 &&
      restoredArchiveCount === archiveSnapshotCount &&
      afterArchiveRestore.length === archiveSnapshotCount &&
      afterArchiveRestore.some(
        (item) => item.id === archiveCandidate.id && item.archived,
      );
    // v11 recurrence round trip over IPC: create carries rule/template fields,
    // completing generates one next occurrence, reopening and re-completing is
    // idempotent, a "this only" edit preserves the series template, and
    // last-day monthly rules store no day anchor.
    const smokeToday = new Date();
    const dayKey = (date: Date) =>
      `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(
        date.getDate(),
      ).padStart(2, "0")}`;
    const recurrenceStart = dayKey(smokeToday);
    const recurrenceNext = dayKey(
      new Date(
        smokeToday.getFullYear(),
        smokeToday.getMonth(),
        smokeToday.getDate() + 1,
      ),
    );
    const recurrenceUntil = dayKey(
      new Date(
        smokeToday.getFullYear(),
        smokeToday.getMonth(),
        smokeToday.getDate() + 2,
      ),
    );
    const recurring = await service.createTodo({
      title: "重复冒烟",
      notes: "模板备注",
      due_date: recurrenceStart,
      repeat_rule: "daily",
      repeat_basis: "due",
      repeat_catch_up: "keep_all",
      repeat_until: recurrenceUntil,
      repeat_count: 3,
      duration_minutes: 15,
      reminder_lead_seconds: 300,
      priority: 2,
      tags: ["重复"],
    });
    const recurrenceDone = await service.setTodoDone(recurring.id, true);
    const seriesAfterFirst = (await service.listAllTodos()).filter(
      (item) => item.recurrence_series_id === recurring.recurrence_series_id,
    );
    const generatedNext = seriesAfterFirst.find(
      (item) => item.recurrence_index === 2,
    );
    const reopened = await service.setTodoDone(recurring.id, false);
    const recompleted = await service.setTodoDone(recurring.id, true);
    const seriesAfterRepeat = (await service.listAllTodos()).filter(
      (item) => item.recurrence_series_id === recurring.recurrence_series_id,
    );
    const nextCopies = seriesAfterRepeat.filter(
      (item) => item.recurrence_index === 2,
    );
    const scopedEdit = generatedNext
      ? await service.updateTodo(generatedNext.id, {
          title: "仅本次",
          recurrence_scope: "this",
        })
      : null;
    const monthlyLast = await service.createTodo({
      title: "月末重复冒烟",
      due_date: "2026-01-31",
      repeat_rule: "monthly",
      repeat_month_mode: "last_day",
      repeat_catch_up: "wait_done",
      repeat_paused: true,
    });
    const monthlyLastOk =
      monthlyLast.repeat_month_mode === "last_day" &&
      monthlyLast.recurrence_anchor_day === null &&
      monthlyLast.repeat_interval === 1 &&
      monthlyLast.repeat_catch_up === "wait_done" &&
      monthlyLast.repeat_paused === true;
    for (const item of seriesAfterRepeat) await service.deleteTodo(item.id);
    await service.deleteTodo(monthlyLast.id);
    const recurrenceRemaining = (await service.listAllTodos()).filter(
      (item) => item.recurrence_series_id === recurring.recurrence_series_id,
    ).length;
    const recurrenceOk =
      recurring.repeat_rule === "daily" &&
      recurring.repeat_interval === 1 &&
      recurring.repeat_basis === null &&
      recurring.repeat_catch_up === null &&
      recurring.repeat_until === recurrenceUntil &&
      recurring.repeat_count === 3 &&
      recurring.recurrence_series_id === recurring.id &&
      recurring.recurrence_index === 1 &&
      recurring.recurrence_cursor_date === recurrenceStart &&
      recurring.recurrence_template?.title === "重复冒烟" &&
      recurring.recurrence_template?.notes === "模板备注" &&
      recurrenceDone.item.done &&
      generatedNext?.due_date === recurrenceNext &&
      generatedNext?.recurrence_index === 2 &&
      generatedNext?.recurrence_series_id === recurring.recurrence_series_id &&
      generatedNext?.recurrence_template?.title === "重复冒烟" &&
      reopened.item.done === false &&
      recompleted.item.done === true &&
      nextCopies.length === 1 &&
      seriesAfterRepeat.length === 2 &&
      scopedEdit?.title === "仅本次" &&
      scopedEdit?.recurrence_template?.title === "重复冒烟" &&
      monthlyLastOk &&
      recurrenceRemaining === 0;
    const todos = {
      ok:
        createdFirst.title === "写周报" &&
        !createdFirst.done &&
        createdFirst.done_at === null &&
        createdFirst.manual_complete === true &&
        cascadedParent.manual_complete === false &&
        createdSecond.priority === 3 &&
        createdSecond.tags[0] === "工作" &&
        patched.notes === "备注内容" &&
        patched.due_date === "2026-12-11" &&
        patched.planned_date === "2026-12-09" &&
        plannedAfterSet.some(
          (item) =>
            item.id === createdFirst.id && item.planned_date === "2026-12-09",
        ) &&
        plannedCleared.planned_date === null &&
        !plannedAfterClear.some((item) => item.id === createdFirst.id) &&
        plannedRestored.planned_date === "2026-12-09" &&
        withProgress.progress.length === 1 &&
        withProgress.progress[0].text === "写完一半" &&
        childDone.item.done &&
        childDone.item.done_at !== null &&
        grandchild.parent_id === childA.id &&
        partial.cascaded.length === 0 &&
        parentOnPartial?.done === false &&
        finalStep.cascaded.some(
          (item) => item.id === cascadedParent.id && item.done,
        ) &&
        finalStep.cascaded.some(
          (item) => item.id === grandchild.id && item.done,
        ) &&
        parentAfterCascade?.done === true &&
        parentAfterCascade?.archived === false &&
        grandchildAfterCascade?.done === true &&
        grandchildAfterCascade?.archived === false &&
        summaryAfterCascade.active === 1 &&
        summaryAfterCascade.completed === 5 &&
        summaryAfterCascade.archived === 0 &&
        summaryAfterCascade.done_today >= 1 &&
        summaryAfterCascade.children[cascadedParent.id]?.total === 2 &&
        summaryAfterCascade.children[cascadedParent.id]?.done === 2 &&
        archivedByAction === 5 &&
        archivedAfterAction.length === 5 &&
        archivedAfterAction.every((item) => item.done && item.archived) &&
        completedAfterAction.length === 0 &&
        resolvedAfterCascade.length === 4 &&
        resolvedAfterCascade.some(
          (item) => item.id === grandchild.id && item.done && item.archived,
        ) &&
        resolvedAfterCascade.some(
          (item) => item.id === cascadedParent.id && item.done && item.archived,
        ) &&
        manualParent.manual_complete === true &&
        manualChildDone.cascaded.length === 0 &&
        manualParentAfterChild?.done === false &&
        manualParentDone.item.done &&
        manualParentDone.item.archived === false &&
        manualParentAfterClick?.done === true &&
        manualParentAfterClick?.archived === false &&
        removedManual === 2 &&
        switchItem.manual_complete === true &&
        switchCleared.manual_complete === false &&
        switchUpdated.manual_complete === true &&
        removedSwitch === 1 &&
        removedWithParent === 4 &&
        afterDelete.every((item) => item.id !== grandchild.id) &&
        afterDelete.every((item) => !item.done) &&
        afterDelete.length === 1 &&
        archivedAfterDelete.length === 1 &&
        completedAfterDelete.length === 0 &&
        cleared === 1 &&
        afterClear.length === 1 &&
        completedAfterClear.length === 0 &&
        archivedAfterClear.length === 1 &&
        unarchived.done &&
        unarchived.archived === false &&
        archivedAfterUnarchive.length === 0 &&
        completedAfterUnarchive.length === 1 &&
        archivedAgain === 1 &&
        clearedArchived === 1 &&
        archivedAfterClearArchived.length === 0 &&
        reorderOk &&
        reparentOk &&
        importOk &&
        archiveSnapshotOk &&
        recurrenceOk,
      created: [createdFirst, createdSecond],
      patched,
      plannedAfterSet: plannedAfterSet.length,
      plannedCleared: plannedCleared.planned_date,
      plannedAfterClear: plannedAfterClear.length,
      plannedRestored: plannedRestored.planned_date,
      progress: withProgress.progress.length,
      parentOnPartial: parentOnPartial?.done ?? null,
      cascadedOnFinal: finalStep.cascaded.length,
      parentDoneAfterCascade: parentAfterCascade?.done ?? null,
      grandchildDoneAfterCascade: grandchildAfterCascade?.done ?? null,
      summaryAfterCascade,
      archivedByAction,
      archivedAfterAction: archivedAfterAction.length,
      completedAfterAction: completedAfterAction.length,
      resolvedAfterCascade: resolvedAfterCascade.length,
      manualParentOnChildDone: manualParentAfterChild?.done ?? null,
      manualParentAfterClick: manualParentAfterClick?.done ?? null,
      removedManual,
      switchUpdated: switchUpdated.manual_complete ?? null,
      removedSwitch,
      removedWithParent,
      afterDelete: afterDelete.length,
      archivedAfterDelete: archivedAfterDelete.length,
      completedAfterDelete: completedAfterDelete.length,
      cleared,
      afterClear: afterClear.length,
      completedAfterClear: completedAfterClear.length,
      archivedAfterClear: archivedAfterClear.length,
      archivedAfterUnarchive: archivedAfterUnarchive.length,
      completedAfterUnarchive: completedAfterUnarchive.length,
      archivedAgain,
      clearedArchived,
      archivedAfterClearArchived: archivedAfterClearArchived.length,
      reorderedIds,
      reorderOk,
      reparentedParentId: reparented.parent_id,
      reparentDepth,
      reparentSubtrees: reparentedSubtrees.length,
      reparentOk,
      importPreview,
      importedTodoCount,
      restoredImportCount,
      importOk,
      recurrenceOk,
      recurrence: {
        generatedDue: generatedNext?.due_date ?? null,
        nextCopies: nextCopies.length,
        scopedTemplateTitle: scopedEdit?.recurrence_template?.title ?? null,
        monthlyLastMode: monthlyLast.repeat_month_mode ?? null,
      },
      archiveSnapshotCount,
      clearedArchivedWithSnapshot,
      restoredArchiveCount,
      archiveSnapshotOk,
    };
    // Task timing sessions round trip over real IPC: settings, start/pause/
    // resume/stop, manual backfill, update and delete. Sessions live in
    // their own SQLite database and never alter todos.json.
    const sessionSettingsBefore = await service.getTaskSessionSettings();
    const sessionSettingsSaved = await service.setTaskSessionSettings(120);
    const sessionStarted = await service.startTaskSession({
      todoId: createdFirst.id,
      note: "冒烟计时",
    });
    const sessionPaused = await service.pauseTaskSession(sessionStarted.id);
    const sessionResumed = await service.resumeTaskSession(sessionStarted.id);
    const sessionStopped = await service.stopTaskSession(sessionStarted.id);
    const sessionManualStart = Date.now() - 600_000;
    const sessionManualEnd = Date.now() - 300_000;
    const sessionManual = await service.addManualTaskSession({
      todoId: createdFirst.id,
      startedAtMs: sessionManualStart,
      endedAtMs: sessionManualEnd,
      note: "冒烟补录",
    });
    const sessionManualUpdated = await service.updateTaskSession(
      sessionManual.id,
      { note: "冒烟补录已改" },
    );
    const sessionTemp = await service.addManualTaskSession({
      todoId: createdFirst.id,
      startedAtMs: sessionManualStart - 60_000,
      endedAtMs: sessionManualStart,
    });
    await service.deleteTaskSession(sessionTemp.id);
    const sessionSettingsRestored = await service.setTaskSessionSettings(
      sessionSettingsBefore.idleThresholdSeconds,
    );
    const sessionsListed = await service.listTaskSessions(createdFirst.id);
    const sessionSmokeOk =
      sessionSettingsBefore.idleThresholdSeconds === 300 &&
      sessionSettingsSaved.idleThresholdSeconds === 120 &&
      sessionStarted.status === "running" &&
      sessionStarted.idleThresholdSeconds === 120 &&
      sessionPaused.status === "paused" &&
      sessionPaused.rawSeconds >= 0 &&
      sessionResumed.status === "running" &&
      sessionStopped.status === "completed" &&
      sessionManual.source === "manual" &&
      sessionManual.rawSeconds === 300 &&
      sessionManual.confirmedSeconds === 300 &&
      sessionManual.inputActiveSeconds >= 0 &&
      sessionManualUpdated.note === "冒烟补录已改" &&
      sessionSettingsRestored.idleThresholdSeconds ===
        sessionSettingsBefore.idleThresholdSeconds &&
      sessionsListed.some((session) => session.id === sessionStarted.id) &&
      sessionsListed.some(
        (session) =>
          session.id === sessionManual.id && session.note === "冒烟补录已改",
      ) &&
      !sessionsListed.some((session) => session.id === sessionTemp.id);

    // Signed update status/settings round trip over real IPC: default off,
    // no staged installer, and an explicit install without staging is
    // rejected without exiting or touching user data; settings are restored.
    const updateBefore = await service.getUpdateStatus();
    const updateAutoSaved = await service.setUpdateAutoCheck(true);
    let updateInstallRejected = false;
    try {
      await service.installUpdate();
    } catch {
      updateInstallRejected = true;
    }
    const updateAfterRejected = await service.getUpdateStatus();
    const updateRestored = await service.setUpdateAutoCheck(
      updateBefore.autoCheck,
    );
    const updateSmokeOk =
      updateBefore.phase === "idle" &&
      updateBefore.autoCheck === false &&
      updateBefore.currentVersion.length > 0 &&
      updateBefore.staged === null &&
      updateAutoSaved.autoCheck === true &&
      updateInstallRejected &&
      updateAfterRejected.phase === "error" &&
      updateAfterRejected.errorCode === "install_failed" &&
      updateAfterRejected.staged === null &&
      updateRestored.autoCheck === false;
    // First-run guide local record over real IPC: the smoke launch is not
    // eligible for the automatic guide, completion persists in the isolated
    // data directory, and no capture state is involved.
    const onboardingBefore = await service.getOnboardingStatus();
    const onboardingPending = await service.takePendingOnboarding();
    const onboardingCompleted = await service.completeOnboarding();
    const onboardingAfter = await service.getOnboardingStatus();
    const onboardingPendingAfter = await service.takePendingOnboarding();
    const onboardingSmokeOk =
      onboardingBefore.completed === false &&
      onboardingPending === false &&
      onboardingCompleted.completed === true &&
      onboardingAfter.completed === true &&
      onboardingPendingAfter === false;
    // Period report snapshots + weekly review decisions over real IPC: opening
    // freezes a snapshot, repeated open returns it unchanged, regeneration
    // keeps the old revision, and review decisions persist in reports.json.
    const periodReviewBefore = await service.getWeeklyReview(recurrenceStart);
    const periodDecision = {
      id: "smoke-review-1",
      at: new Date().toISOString(),
      step: "next_week" as const,
      targetId: recurring.id,
      targetTitle: recurring.title,
      decision: "keep",
      note: "冒烟周回顾决定",
    };
    const periodReviewSaved = await service.saveWeeklyReview(recurrenceStart, [
      periodDecision,
    ]);
    const periodReportFirst = await service.openPeriodReport(
      "week",
      recurrenceStart,
      false,
    );
    const periodReportAgain = await service.openPeriodReport(
      "week",
      recurrenceStart,
      false,
    );
    const periodReportRegenerated = await service.openPeriodReport(
      "week",
      recurrenceStart,
      true,
    );
    const periodReportMonth = await service.openPeriodReport(
      "month",
      recurrenceStart,
      false,
    );
    const periodReviewAfter = await service.getWeeklyReview(recurrenceStart);
    const periodReportBasicOk = (snapshot: typeof periodReportFirst.current) =>
      (snapshot.status === "ready" && snapshot.summary !== null) ||
      (snapshot.status === "insufficient" &&
        snapshot.summary === null &&
        snapshot.note.length > 0);
    const periodSmokeOk =
      periodReviewBefore.decisions.length === 0 &&
      periodReviewSaved.decisions.length === 1 &&
      periodReviewSaved.decisions[0].targetTitle === recurring.title &&
      periodReportFirst.current.revision === 1 &&
      periodReportFirst.history.length === 1 &&
      periodReportAgain.current.id === periodReportFirst.current.id &&
      periodReportAgain.history.length === 1 &&
      periodReportRegenerated.current.revision === 2 &&
      periodReportRegenerated.history.map((item) => item.revision).join(",") ===
        "2,1" &&
      periodReportRegenerated.history[1].id === periodReportFirst.current.id &&
      periodReportRegenerated.current.definitions.length >= 6 &&
      periodReportMonth.current.kind === "month" &&
      periodReportBasicOk(periodReportFirst.current) &&
      periodReportBasicOk(periodReportRegenerated.current) &&
      periodReportBasicOk(periodReportMonth.current) &&
      periodReviewAfter.decisions.length === 1 &&
      periodReviewAfter.decisions[0].decision === "keep" &&
      periodReviewAfter.decisions[0].targetTitle === recurring.title;
    // Complete archive round trip over real IPC: export a manifest-checked
    // zip, preview it, restore it (removing a later todo), then restore the
    // automatic pre-restore point to undo the archive restore.
    const archivePath =
      status.data_dir.replace(/[\\/]+$/, "") + "\\flowdesk-smoke-archive.zip";
    const todosBeforeArchive = await service.listAllTodos();
    const sessionsBeforeArchive = await service.listTaskSessions();
    await service.exportArchiveTo(archivePath);
    const archivePreview = await service.previewArchiveFile(archivePath);
    const archiveProbe = await service.createTodo({ title: "归档恢复探测" });
    const todosWithArchiveProbe = await service.listAllTodos();
    const archiveRestore = await service.restoreArchiveFile(archivePath);
    const todosAfterArchiveRestore = await service.listAllTodos();
    const sessionsAfterArchiveRestore = await service.listTaskSessions();
    const restorePoints = await service.listRestorePoints();
    const preRestorePoint = archiveRestore.restorePoint;
    const archiveUndo = preRestorePoint
      ? await service.restoreRestorePoint(preRestorePoint.id)
      : null;
    const todosAfterArchiveUndo = await service.listAllTodos();
    const sessionsAfterArchiveUndo = await service.listTaskSessions();
    const periodReviewAfterArchive =
      await service.getWeeklyReview(recurrenceStart);
    const archiveSmokeOk =
      archivePreview.compatible &&
      archivePreview.format === "flowdesk-archive" &&
      archivePreview.secretsIncluded === false &&
      archivePreview.modules.some(
        (module) => module.name === "todos" && module.status === "ok",
      ) &&
      archivePreview.modules.some(
        (module) => module.name === "stats" && module.status === "ok",
      ) &&
      archivePreview.modules.some(
        (module) =>
          module.name === "task_sessions" &&
          module.status === "ok" &&
          (module.count ?? 0) >= 2,
      ) &&
      archivePreview.modules.some(
        (module) =>
          module.name === "foreground_segments" && module.status === "ok",
      ) &&
      archivePreview.modules.some(
        (module) =>
          module.name === "period_reports" &&
          module.status === "ok" &&
          (module.count ?? 0) >= 4,
      ) &&
      archivePreview.warnings.some((warning) => warning.includes("WebView")) &&
      archiveRestore.failedCount === 0 &&
      preRestorePoint !== null &&
      archiveRestore.modules.some(
        (module) => module.name === "todos" && module.status === "restored",
      ) &&
      archiveRestore.modules.some(
        (module) =>
          module.name === "task_sessions" && module.status === "restored",
      ) &&
      archiveRestore.modules.some(
        (module) =>
          module.name === "period_reports" && module.status === "restored",
      ) &&
      periodReviewAfterArchive.decisions.length === 1 &&
      periodReviewAfterArchive.decisions[0].targetTitle === recurring.title &&
      sessionsAfterArchiveRestore.length === sessionsBeforeArchive.length &&
      sessionsAfterArchiveRestore.some(
        (session) => session.id === sessionManual.id,
      ) &&
      sessionsAfterArchiveUndo.length === sessionsBeforeArchive.length &&
      todosAfterArchiveRestore.length === todosBeforeArchive.length &&
      !todosAfterArchiveRestore.some((item) => item.id === archiveProbe.id) &&
      restorePoints.some(
        (point) =>
          point.id === preRestorePoint.id && point.reason === "before-restore",
      ) &&
      archiveUndo !== null &&
      archiveUndo.failedCount === 0 &&
      todosAfterArchiveUndo.length === todosWithArchiveProbe.length &&
      todosAfterArchiveUndo.some((item) => item.id === archiveProbe.id);
    // Day timeline + deterministic daily report over real IPC: the command
    // returns one day with seven comparison days and the three independent
    // time metrics; the report payload carries no window titles or paths.
    const dayOverview = await service.getDayOverview(today, false);
    const timelineSmokeOk =
      dayOverview.timeline.date === today &&
      dayOverview.report.date === today &&
      dayOverview.report.previousSevenDays.length === 7 &&
      dayOverview.timeline.foregroundSeconds ===
        dayOverview.report.summary.foregroundSeconds &&
      dayOverview.timeline.inputActiveSeconds ===
        dayOverview.report.summary.inputActiveSeconds;
    await invoke("smoke_complete", {
      result: {
        ok:
          interactions.ok &&
          todos.ok &&
          network.today.date === today &&
          network.selection.mode === "auto" &&
          networkSelection.mode === "auto" &&
          networkAfter.selection.mode === "auto" &&
          networkBudgetOk &&
          trayOk &&
          quickCaptureOk &&
          breakOk &&
          privacyOk &&
          sessionSmokeOk &&
          archiveSmokeOk &&
          updateSmokeOk &&
          onboardingSmokeOk &&
          periodSmokeOk &&
          timelineSmokeOk &&
          Array.isArray(archive.network) &&
          Array.isArray(networkAfter.interfaces) &&
          status.paused &&
          !resumed.paused &&
          paused.paused &&
          (archive.schema === "flowdesk-desktop/v1" ||
            archive.schema === "keymouse-desktop/v1") &&
          archive.metadata.length > 0 &&
          archive.activity.length > 0 &&
          report.current.totals.keys === 7 &&
          report.current.totals.clicks === 3 &&
          after.current.totals.total === 10,
        interactions,
        todos,
        network,
        networkSelection,
        networkAfter,
        networkBudget: {
          saved: networkBudgetSaved,
          reset: networkBudgetReset,
          restored: networkBudgetRestored,
          ok: networkBudgetOk,
        },
        tray: {
          before: trayBefore,
          toggled: trayToggled,
          restored: trayRestored,
          ok: trayOk,
        },
        quickCapture: {
          before: quickCaptureBefore,
          disabled: quickCaptureDisabled,
          afterInvalid: quickCaptureAfterInvalid,
          restored: quickCaptureRestored,
          invalidRejected: quickCaptureInvalidRejected,
          literalSaved: quickCaptureLiteralOk,
          ok: quickCaptureOk,
        },
        breakReminder: {
          before: breakBefore,
          statusBefore: breakStatusBefore,
          saved: breakSaved,
          afterInvalid: breakAfterInvalid,
          statusEnabled: breakStatusEnabled,
          restStarted: breakRestStarted,
          restEnded: breakRestEnded,
          restored: breakRestored,
          statusRestored: breakStatusRestored,
          invalidRejected: breakInvalidRejected,
          ok: breakOk,
        },
        privacy: {
          before: privacyBefore,
          saved: privacySaved,
          afterInvalid: privacyAfterInvalid,
          restored: privacyRestored,
          observedCount: observedApps.length,
          invalidRejected: privacyInvalidRejected,
          ok: privacyOk,
        },
        sessions: {
          settingsBefore: sessionSettingsBefore,
          settingsSaved: sessionSettingsSaved,
          settingsRestored: sessionSettingsRestored,
          started: sessionStarted,
          paused: sessionPaused,
          resumed: sessionResumed,
          stopped: sessionStopped,
          manual: sessionManual,
          manualUpdated: sessionManualUpdated,
          listed: sessionsListed.length,
          archiveRestoreCount: sessionsAfterArchiveRestore.length,
          ok: sessionSmokeOk,
        },
        archive: {
          preview: archivePreview,
          restore: archiveRestore,
          undo: archiveUndo,
          restorePointCount: restorePoints.length,
          ok: archiveSmokeOk,
        },
        update: {
          before: updateBefore,
          autoSaved: updateAutoSaved,
          afterRejected: updateAfterRejected,
          restored: updateRestored,
          installRejected: updateInstallRejected,
          ok: updateSmokeOk,
        },
        onboarding: {
          before: onboardingBefore,
          pending: onboardingPending,
          completed: onboardingCompleted,
          after: onboardingAfter,
          pendingAfter: onboardingPendingAfter,
          ok: onboardingSmokeOk,
        },
        periodReport: {
          first: periodReportFirst.current,
          regenerated: periodReportRegenerated.current,
          month: periodReportMonth.current,
          review: periodReviewAfter,
          savedDecision: periodDecision,
          ok: periodSmokeOk,
        },
        timeline: {
          date: dayOverview.timeline.date,
          granularity: dayOverview.timeline.granularity,
          foregroundSeconds: dayOverview.timeline.foregroundSeconds,
          previousSevenDays: dayOverview.report.previousSevenDays.length,
          reportHasAnyData: dayOverview.report.hasAnyData,
          ok: timelineSmokeOk,
        },
        desktop: service.desktop,
        status,
        resumed,
        paused,
        backupSchema: archive.schema,
        backupDays: archive.metadata.length,
        report,
        after,
      },
    });
  } catch (error) {
    await invoke("smoke_complete", {
      result: { ok: false, error: String(error) },
    });
  }
}
