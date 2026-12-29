import fs from "node:fs";
import { fileURLToPath } from "node:url";

// Layout-ordered concatenation of the TodoMeetings source files. Source-text
// tests scan this bundle so assertions spanning the original single file keep
// working after the split, while the editor model, context, tabs, picker and
// calendar remain independently editable modules.
const SOURCE_FILES = [
  "meetingEditorModel.ts",
  "MeetingKindIcon.tsx",
  "MeetingOccurrenceContext.tsx",
  "MeetingEditorBasicsTab.tsx",
  "MeetingEditorLinksTab.tsx",
  "MeetingEditorSummaryTab.tsx",
  "MeetingEditorScheduleTab.tsx",
  "MeetingTodoPicker.tsx",
  "MeetingEditor.tsx",
  "TodoMeetings.tsx",
];

export const todoMeetingsSource = SOURCE_FILES.map((name) =>
  fs.readFileSync(fileURLToPath(new URL("./" + name, import.meta.url)), "utf8"),
).join("\n");
