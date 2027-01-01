import { invoke } from "@tauri-apps/api/core";
import { desktop } from "./runtime";

export type UpdatePhase =
  | "idle"
  | "checking"
  | "available"
  | "downloading"
  | "ready"
  | "up_to_date"
  | "offline"
  | "error";

export type UpdateRelease = {
  version: string;
  tag: string;
  publishedAt: string;
  notes: string;
  assetName: string;
  assetUrl: string;
  assetSize: number;
  sha256: string;
};

export type StagedUpdateInfo = {
  version: string;
  tag: string;
  assetName: string;
  size: number;
  sha256: string;
  stagedAt: string;
};

export type UpdateStatus = {
  currentVersion: string;
  phase: UpdatePhase;
  autoCheck: boolean;
  lastCheckedAt: string;
  lastCheckedDate: string;
  release: UpdateRelease | null;
  staged: StagedUpdateInfo | null;
  message: string;
  errorCode: string;
};

export const DEFAULT_UPDATE_STATUS: UpdateStatus = {
  currentVersion: "",
  phase: "idle",
  autoCheck: false,
  lastCheckedAt: "",
  lastCheckedDate: "",
  release: null,
  staged: null,
  message: "",
  errorCode: "",
};

export async function getUpdateStatus(): Promise<UpdateStatus> {
  if (!desktop) return { ...DEFAULT_UPDATE_STATUS };
  return invoke<UpdateStatus>("get_update_status");
}

export async function setUpdateAutoCheck(
  autoCheck: boolean,
): Promise<UpdateStatus> {
  if (!desktop) {
    return { ...DEFAULT_UPDATE_STATUS, autoCheck };
  }
  return invoke<UpdateStatus>("set_update_auto_check", { autoCheck });
}

export async function checkForUpdate(): Promise<UpdateStatus> {
  if (!desktop) {
    return {
      ...DEFAULT_UPDATE_STATUS,
      phase: "offline",
      errorCode: "offline",
      message: "桌面端可用；浏览器预览不会检查更新",
    };
  }
  return invoke<UpdateStatus>("check_for_update");
}

export async function downloadUpdate(): Promise<UpdateStatus> {
  if (!desktop) {
    return {
      ...DEFAULT_UPDATE_STATUS,
      phase: "error",
      errorCode: "offline",
      message: "桌面端可用；浏览器预览无法下载更新",
    };
  }
  return invoke<UpdateStatus>("download_update");
}

export async function installUpdate(): Promise<UpdateStatus> {
  if (!desktop) {
    throw new Error("请先下载并校验更新包");
  }
  return invoke<UpdateStatus>("install_update");
}

export async function takePendingUpdateCheck(): Promise<boolean> {
  if (!desktop) return false;
  return invoke<boolean>("take_pending_update_check");
}
