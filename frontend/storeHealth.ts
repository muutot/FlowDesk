import type { StoreHealth } from "./types";

export type StoreHealthWarning = {
  /** Stable React key derived from the store kind and file path. */
  key: string;
  label: string;
  path: string;
  title: string;
  detail: string;
  quarantinedTo: string | null;
  recovery: string;
};

type StoreKind = "todos" | "meetings" | "other";

function storeKind(path: string): StoreKind {
  const name = path.replace(/\\/g, "/").split("/").pop() ?? "";
  if (name === "todos.json") return "todos";
  if (name === "meetings.json") return "meetings";
  return "other";
}

function storeLabel(kind: StoreKind): string {
  if (kind === "todos") return "待办数据";
  if (kind === "meetings") return "会议数据";
  return "本地数据";
}

function unsupportedVersion(loadError: string): boolean {
  return loadError.includes("版本") && loadError.includes("不受支持");
}

function recoveryHint(
  kind: StoreKind,
  path: string,
  version: boolean,
  quarantined: boolean,
): string {
  if (kind === "todos") {
    if (version)
      return `请升级 FlowDesk 到支持该文件的版本，或导入备份、在设置 → 备份 → 恢复清单快照中恢复；也可以修复或移走 ${path} 后重启。`;
    if (quarantined)
      return `旧数据仍保存在隔离文件中；请导入备份，或在设置 → 备份 → 恢复清单快照中恢复，也可以修复或移走 ${path} 后重启。`;
    return `请导入备份，或在设置 → 备份 → 恢复清单快照中恢复；也可以修复或移走 ${path} 后重启。`;
  }
  if (kind === "meetings") {
    if (version)
      return `请升级 FlowDesk 到支持该文件的版本，或修复、移走 ${path} 后重启应用。`;
    if (quarantined)
      return `旧数据仍保存在隔离文件中；确认后可修复或移走 ${path} 后重启应用。`;
    return `请修复或移走 ${path} 后重启应用。`;
  }
  return `请修复或移走 ${path} 后重启应用，或从备份导入。`;
}

/** Whether a store needs a persistent warning bar on the todo page. */
export function isStoreUnhealthy(health: StoreHealth): boolean {
  return (
    health.read_only ||
    Boolean(health.load_error) ||
    Boolean(health.quarantined_to)
  );
}

/**
 * Map backend store health to persistent warnings. Healthy stores and the
 * browser demo's empty list produce no warnings. A newer-schema, unreadable or
 * quarantined file always names the store path, any `.bad` copy and how to
 * recover instead of presenting an empty list as normal data.
 */
export function storeHealthWarnings(
  stores: StoreHealth[],
): StoreHealthWarning[] {
  const warnings: StoreHealthWarning[] = [];
  for (const store of stores) {
    if (!isStoreUnhealthy(store)) continue;
    const kind = storeKind(store.path);
    const label = storeLabel(kind);
    const loadError = (store.load_error ?? "").trim();
    const version = unsupportedVersion(loadError);
    let title: string;
    let detail: string;
    if (store.quarantined_to) {
      title = `${label}原文件已隔离保留`;
      detail = loadError || "原文件内容无法读取";
    } else if (store.read_only) {
      title = version ? `${label}版本不受支持，已暂停写入` : `${label}已暂停写入`;
      detail = loadError || "文件无法安全读取，已暂停写入以保护原文件";
    } else {
      title = `${label}读取异常`;
      detail = loadError || "文件读取异常";
    }
    warnings.push({
      key: `${kind}:${store.path}`,
      label,
      path: store.path,
      title,
      detail,
      quarantinedTo: store.quarantined_to,
      recovery: recoveryHint(
        kind,
        store.path,
        version,
        Boolean(store.quarantined_to),
      ),
    });
  }
  return warnings;
}

/** One-line warning text: store path, quarantine copy and recovery steps. */
export function formatStoreHealthWarning(warning: StoreHealthWarning): string {
  const isolated = warning.quarantinedTo
    ? `，已隔离到 ${warning.quarantinedTo}`
    : "";
  return `${warning.title}：文件 ${warning.path} — ${warning.detail}${isolated}。${warning.recovery}`;
}
