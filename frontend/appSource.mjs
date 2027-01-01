import fs from "node:fs";
import { fileURLToPath } from "node:url";

const SOURCE_FILES = [
  "navigation.ts",
  "Dialog.tsx",
  "useAppEnvironment.ts",
  "useAppPreferences.ts",
  "useRangeSelection.ts",
  "useDesktopSettings.ts",
  "config.ts",
  "useConfigSettings.ts",
  "smokeTest.ts",
  "useForegroundView.ts",
  "useDesktopErrorEvents.ts",
  "windowCommands.ts",
  "useReportAnalytics.ts",
  "useAppsView.ts",
  "Sidebar.tsx",
  "MainCornerTools.tsx",
  "PageHeading.tsx",
  "RangeBar.tsx",
  "AppearanceSettings.tsx",
  "StartupSettings.tsx",
  "StorageSettings.tsx",
  "BackupSettings.tsx",
  "ArchiveSettings.tsx",
  "ArchiveDialogs.tsx",
  "archive.ts",
  "PrivacySettings.tsx",
  "ConfigSettings.tsx",
  "SettingsPage.tsx",
  "OverviewPage.tsx",
  "AnalyticsPage.tsx",
  "KeyboardPage.tsx",
  "AppsPage.tsx",
  "ForegroundPage.tsx",
  "SessionsPage.tsx",
  "TrafficMonitorImportDialog.tsx",
  "AppDialogs.tsx",
  "App.tsx",
];

// Read App.tsx together with the modules it was split into, in layout order,
// so source-wiring tests can keep scanning the composed app source without
// depending on the exact file boundaries.
export const appSource = SOURCE_FILES.map((name) =>
  fs.readFileSync(fileURLToPath(new URL("./" + name, import.meta.url)), "utf8"),
).join("\n");
