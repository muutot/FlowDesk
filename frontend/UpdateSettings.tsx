import { useEffect, useState } from "react";
import * as service from "./service";
import { Note, Panel } from "./components";
import type { UpdateBusy } from "./useUpdateSettings";

export type UpdateSettingsProps = {
  status: service.UpdateStatus;
  ready: boolean;
  busy: UpdateBusy;
  error: string;
  onCheck: () => void;
  onDownload: () => void;
  onInstall: () => void;
  onAutoCheckChange: (enabled: boolean) => void;
};

export function formatUpdateBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "大小未知";
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  if (bytes >= 1024) {
    return `${Math.round(bytes / 1024)} KB`;
  }
  return `${Math.round(bytes)} B`;
}

export function formatUpdateTime(value: string): string {
  if (!value) return "尚未检查";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const pad = (part: number) => String(part).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(
    date.getDate(),
  )} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export default function UpdateSettings({
  status,
  ready,
  busy,
  error,
  onCheck,
  onDownload,
  onInstall,
  onAutoCheckChange,
}: UpdateSettingsProps) {
  const [confirmingInstall, setConfirmingInstall] = useState(false);
  useEffect(() => {
    if (!status.staged) setConfirmingInstall(false);
  }, [status.staged]);
  const unavailable = !service.desktop || !ready;
  const actionsDisabled = unavailable || busy !== null;
  const checking = busy === "checking" || status.phase === "checking";
  const downloading = busy === "downloading" || status.phase === "downloading";
  const installing = busy === "installing";
  const release = status.release;
  const staged = status.staged;
  const message = error || status.message;
  const messageIsError =
    Boolean(error) ||
    status.phase === "error" ||
    status.errorCode === "install_failed";
  const versionLabel = status.currentVersion
    ? `v${status.currentVersion}`
    : "—";
  const downloadLabel = downloading
    ? "正在下载…"
    : status.phase === "error" && release
      ? "重新下载并校验"
      : "下载并校验更新包";

  return (
    <Panel
      title="应用更新"
      eyebrow="UPDATES"
      hint="检查更新只访问 GitHub Release 的已签名清单，并先验证 Ed25519 签名再解析内容。默认关闭自动检查；开启后每天最多检查一次，离线或失败不会弹窗打断。下载和安装都需要你明确确认，安装前会暂停采集并保存数据，全程不会请求管理员权限。"
    >
      <div className="setting-row">
        <div>
          <b>当前版本 {versionLabel}</b>
          <p>
            最近检查：{formatUpdateTime(status.lastCheckedAt)}
            。更新包来自 GitHub Release，下载前后都会校验签名清单与
            SHA-256，版本不匹配、降级包、超大包和校验失败的安装包都会被拒绝。
          </p>
        </div>
        <div className="setting-row-side update-actions">
          <button
            type="button"
            className="secondary-button"
            disabled={actionsDisabled || checking || downloading || installing}
            onClick={onCheck}
          >
            {checking ? "检查中…" : "检查更新"}
          </button>
        </div>
      </div>
      <div className="setting-row">
        <div>
          <b>自动检查更新（每天最多一次）</b>
          <p>
            默认关闭。开启后仅在应用启动时检查一次，同一天不会重复检查；
            检查到新版本只更新托盘菜单提示，不会自动下载或安装，也不会在无窗口时创建
            WebView。
          </p>
        </div>
        <button
          className={"switch " + (status.autoCheck ? "on" : "")}
          role="switch"
          aria-label="自动检查更新"
          aria-checked={status.autoCheck}
          disabled={unavailable || busy !== null}
          onClick={() => onAutoCheckChange(!status.autoCheck)}
        >
          <i />
        </button>
      </div>
      <div className="update-status" aria-live="polite">
        {message && (
          <p
            className={
              messageIsError
                ? "error-text update-status-text"
                : "update-status-text"
            }
            role="status"
          >
            {message}
          </p>
        )}
        {!message && <p className="update-status-text">尚未检查更新。</p>}
      </div>
      {release && (
        <div className="update-release">
          <div className="update-release-head">
            <b>新版本 v{release.version}</b>
            <span>
              {formatUpdateTime(release.publishedAt)} ·{" "}
              {formatUpdateBytes(release.assetSize)}
            </span>
          </div>
          <p className="todo-field-hint update-asset-name">
            更新包：{release.assetName}
          </p>
          <div className="update-notes" aria-label="更新说明">
            {release.notes.trim() || "（无更新说明）"}
          </div>
          {!staged && (
            <div className="update-actions">
              <button
                type="button"
                className="secondary-button"
                disabled={
                  actionsDisabled || checking || downloading || installing
                }
                onClick={onDownload}
              >
                {downloadLabel}
              </button>
            </div>
          )}
        </div>
      )}
      {staged && (
        <div className="update-staged">
          <b>待安装 v{staged.version}</b>
          <p className="todo-field-hint">
            安装包已下载并通过签名与 SHA-256 校验（
            {formatUpdateBytes(staged.size)}
            ）。安装时应用会先暂停采集、保存数据，
            然后以当前用户静默启动安装程序并退出。
          </p>
          {!confirmingInstall ? (
            <div className="update-actions">
              <button
                type="button"
                className="primary-button"
                disabled={
                  actionsDisabled || checking || downloading || installing
                }
                onClick={() => setConfirmingInstall(true)}
              >
                {installing ? "正在准备安装…" : "安装并重启"}
              </button>
            </div>
          ) : (
            <div
              className="update-confirm"
              role="group"
              aria-label="确认安装更新"
            >
              <p>
                确认安装 v{staged.version}？应用会保存全部数据后退出，
                安装程序将在当前用户目录静默安装；安装失败时旧版本与数据保持不变。
              </p>
              <div className="update-actions">
                <button
                  type="button"
                  className="primary-button"
                  disabled={unavailable || busy !== null}
                  onClick={onInstall}
                >
                  确认安装并退出
                </button>
                <button
                  type="button"
                  className="secondary-button"
                  disabled={busy !== null}
                  onClick={() => setConfirmingInstall(false)}
                >
                  取消
                </button>
              </div>
            </div>
          )}
        </div>
      )}
      <p className="todo-field-hint update-smartscreen-note">
        说明：应用内签名用于验证更新清单来源，当前安装包尚未购买 Authenticode
        代码签名证书，因此 Windows SmartScreen
        在首次运行安装包时仍可能提示“未知发布者”；请以上述签名校验结果和 GitHub
        Release 为准。
      </p>
      {!service.desktop && (
        <Note>桌面端可用；浏览器预览无法检查、下载或安装更新。</Note>
      )}
    </Panel>
  );
}
