import { invoke } from "@tauri-apps/api/core";
import type {
  ArchivePreview,
  ArchiveRestoreResult,
  RestorePointInfo,
} from "../types";
import { desktop } from "./runtime";

const DESKTOP_ONLY = "完整归档仅在 FlowDesk 桌面端可用";

/** Default file name for a complete `.flowdesk-archive.zip` export. */
export function archiveFileName(date = new Date()): string {
  return `flowdesk-archive-${date.toISOString().slice(0, 10)}.flowdesk-archive.zip`;
}

/** Write a complete archive straight to a path (used by the dialog flow and
 *  by the isolated desktop smoke test; binary bytes never cross IPC). */
export async function exportArchiveTo(path: string): Promise<void> {
  if (!desktop) throw new Error(DESKTOP_ONLY);
  return invoke("export_archive_to", { path });
}

/** Pick a destination and export one complete archive. Returns false when the
 *  user cancels the save dialog. */
export async function exportArchive(): Promise<boolean> {
  if (!desktop) throw new Error(DESKTOP_ONLY);
  const { save } = await import("@tauri-apps/plugin-dialog");
  const path = await save({
    defaultPath: archiveFileName(),
    filters: [{ name: "FlowDesk 完整归档", extensions: ["zip"] }],
  });
  if (!path) return false;
  await exportArchiveTo(path);
  return true;
}

/** Read-only manifest and schema preview for a chosen archive file. */
export async function previewArchiveFile(
  path: string,
): Promise<ArchivePreview> {
  if (!desktop) throw new Error(DESKTOP_ONLY);
  return invoke<ArchivePreview>("preview_archive_file", { path });
}

/** Pick and preview an archive without changing any local data. `null` means
 *  the user cancelled the open dialog. */
export async function chooseArchivePreview(): Promise<{
  path: string;
  preview: ArchivePreview;
} | null> {
  if (!desktop) throw new Error(DESKTOP_ONLY);
  const { open } = await import("@tauri-apps/plugin-dialog");
  const path = await open({
    multiple: false,
    filters: [
      {
        name: "FlowDesk 完整归档 (*.flowdesk-archive.zip)",
        extensions: ["zip"],
      },
      { name: "所有文件", extensions: ["*"] },
    ],
  });
  if (!path) return null;
  const preview = await previewArchiveFile(path);
  return { path, preview };
}

/** Restore a complete archive under maintenance mode and return the
 *  per-module report. Incompatible or damaged files fail without changes. */
export async function restoreArchiveFile(
  path: string,
): Promise<ArchiveRestoreResult> {
  if (!desktop) throw new Error(DESKTOP_ONLY);
  return invoke<ArchiveRestoreResult>("restore_archive_file", { path });
}

/** Unified restore-point list newest first; empty in browser preview. */
export async function listRestorePoints(): Promise<RestorePointInfo[]> {
  if (!desktop) return [];
  return invoke<RestorePointInfo[]>("list_restore_points");
}

/** Restore one automatic point (or the legacy todo snapshot) through the
 *  desktop command so open stores reload immediately. */
export async function restoreRestorePoint(
  id: string,
): Promise<ArchiveRestoreResult> {
  if (!desktop) throw new Error(DESKTOP_ONLY);
  return invoke<ArchiveRestoreResult>("restore_restore_point", { id });
}
