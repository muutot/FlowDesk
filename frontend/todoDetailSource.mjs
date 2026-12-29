import fs from "node:fs";
import { fileURLToPath } from "node:url";

// Layout-ordered concatenation of the TodoDetail source files. Source-text
// tests scan this bundle so assertions spanning the original single file keep
// working after the split, while hooks, tab panels and the meeting picker
// remain independently editable modules.
const SOURCE_FILES = [
  "todoProgressEdit.ts",
  "useTodoProgressEditor.ts",
  "useTodoDetailSubs.ts",
  "useTodoChildReorder.ts",
  "useTodoMeetingLinks.ts",
  "TodoDetail.tsx",
  "TodoDetailFieldsTab.tsx",
  "TodoDetailSubsTab.tsx",
  "TodoDetailProgressTab.tsx",
  "TodoDetailMeetingsTab.tsx",
  "TodoMeetingPicker.tsx",
];

export const todoDetailSource = SOURCE_FILES.map((name) =>
  fs.readFileSync(fileURLToPath(new URL("./" + name, import.meta.url)), "utf8"),
).join("\n");
