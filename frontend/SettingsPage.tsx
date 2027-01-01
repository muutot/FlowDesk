import { number } from "./lib";
import { Panel } from "./components";
import CategorySettings from "./CategorySettings";
import AppearanceSettings, {
  type AppearanceSettingsProps,
} from "./AppearanceSettings";
import StartupSettings, { type StartupSettingsProps } from "./StartupSettings";
import StorageSettings, { type StorageSettingsProps } from "./StorageSettings";
import BackupSettings, { type BackupSettingsProps } from "./BackupSettings";
import PrivacySettings, { type PrivacySettingsProps } from "./PrivacySettings";
import ConfigSettings, { type ConfigSettingsProps } from "./ConfigSettings";
import type { ForegroundReport } from "./types";

export const settingsTabs = [
  { key: "appearance", label: "外观" },
  { key: "startup", label: "启动" },
  { key: "storage", label: "采集存储" },
  { key: "backup", label: "数据备份" },
  { key: "categories", label: "应用分类" },
  { key: "privacy", label: "隐私" },
  { key: "advanced", label: "高级配置" },
] as const;
export type SettingsTab = (typeof settingsTabs)[number]["key"];

const EMPTY_ASSIGNMENTS: { app: string; category: string }[] = [];

export interface SettingsPageProps {
  tab: SettingsTab;
  onTabChange: (tab: SettingsTab) => void;
  onReplayOnboarding: () => void;
  appearance: AppearanceSettingsProps;
  startup: StartupSettingsProps;
  storage: StorageSettingsProps;
  backup: BackupSettingsProps;
  privacy: PrivacySettingsProps;
  config: ConfigSettingsProps;
  foreground: ForegroundReport | null;
  appIcons: Record<string, string>;
  refreshData: () => void;
}

export default function SettingsPage({
  tab: settingsTab,
  onTabChange,
  onReplayOnboarding,
  appearance,
  startup,
  storage,
  backup,
  privacy,
  config,
  foreground,
  appIcons,
  refreshData,
}: SettingsPageProps) {
  return (
    <>
      <div className="settings-tabs" role="tablist" aria-label="偏好设置分组">
        {settingsTabs.map((tab) => (
          <button
            key={tab.key}
            type="button"
            role="tab"
            aria-selected={settingsTab === tab.key}
            className={settingsTab === tab.key ? "selected" : ""}
            onClick={() => onTabChange(tab.key)}
          >
            {tab.label}
          </button>
        ))}
      </div>
      <div className="settings-tab-panel" role="tabpanel">
        {settingsTab === "appearance" && (
          // 外观设置
          <AppearanceSettings {...appearance} />
        )}
        {settingsTab === "startup" && (
          // 启动与系统（含新手引导重放入口）
          <StartupSettings
            {...startup}
            onReplayOnboarding={onReplayOnboarding}
          />
        )}
        {settingsTab === "storage" && <StorageSettings {...storage} />}
        {settingsTab === "backup" && <BackupSettings {...backup} />}
        {settingsTab === "privacy" && <PrivacySettings {...privacy} />}
        {settingsTab === "advanced" && (
          // 高级配置
          <ConfigSettings {...config} />
        )}
        {settingsTab === "categories" && (
          <Panel
            title="应用分类"
            eyebrow="CUSTOM CATEGORIES"
            action={
              <span className="panel-tag">
                {number(foreground?.categories.length ?? 0)} 类
              </span>
            }
          >
            <CategorySettings
              assignments={foreground?.assignments ?? EMPTY_ASSIGNMENTS}
              icons={appIcons}
              onChange={refreshData}
            />
          </Panel>
        )}
      </div>
    </>
  );
}
