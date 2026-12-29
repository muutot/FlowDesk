import fs from "node:fs";
import { fileURLToPath } from "node:url";

// Layout-ordered concatenation of the TodoPage source files. Source-text tests
// scan this bundle so assertions spanning the original single file keep
// working after the split, while hooks and dialogs remain independently
// editable modules.
const SOURCE_FILES = [
  "TodoDeleteDialog.tsx",
  "TodoModal.tsx",
  "TodoListRow.tsx",
  "useTodoMyDay.ts",
  "useTodoFilters.ts",
  "useWeeklyReviewDialog.ts",
  "useTodoListModel.ts",
  "useTodoChildView.ts",
  "useTodoListDrag.ts",
  "useTodoShortcuts.ts",
  "useTodoCreateDialog.ts",
  "useTodoDetailController.ts",
  "useTodoRowActions.tsx",
  "useTodoData.ts",
  "TodoReviewDialog.tsx",
  "TodoFilterDialog.tsx",
  "TodoPageHeader.tsx",
  "TodoListTree.tsx",
  "TodoListPanel.tsx",
  "TodoPageDialogs.tsx",
  "TodoPage.tsx",
  "TodoCreateDialog.tsx",
];

export const todoPageSource = SOURCE_FILES.map((name) =>
  fs.readFileSync(fileURLToPath(new URL("./" + name, import.meta.url)), "utf8"),
).join("\n");
