import { Check, Power, ShieldCheck } from "lucide-react";
import * as service from "./service";
import { Panel } from "./components";

export type PrivacySettingsProps = {
  onQuitRequest: () => void;
};

export default function PrivacySettings({
  onQuitRequest,
}: PrivacySettingsProps) {
  return (
    <Panel
      title="隐私边界"
      eyebrow="BUILT TO BE PRIVATE"
      hint="活动明细仅保存在本机。若手动启用 MongoDB，日统计会按你的配置同步。"
      className="privacy-panel"
    >
      <div className="privacy-summary">
        <span className="privacy-summary-icon" aria-hidden="true">
          <ShieldCheck size={24} />
        </span>
        <div>
          <h3>统计行为，不记录内容</h3>
          <p>只保留输入活动的统计，不读取你的私人内容。</p>
        </div>
      </div>
      <dl className="privacy-boundaries">
        <div className="privacy-allowed">
          <dt>
            <Check size={16} aria-hidden="true" />
            仅记录统计
          </dt>
          <dd>键名计数、点击次数</dd>
          <dd>滚动方向、应用名称</dd>
        </div>
        <div>
          <dt>
            <ShieldCheck size={16} aria-hidden="true" />
            不记录内容
          </dt>
          <dd>输入文本、密码</dd>
          <dd>窗口标题、剪贴板</dd>
        </div>
      </dl>
      <div className="privacy-footer">
        <p>
          关闭窗口仅收起至托盘，继续采集。
          <br />
          保存并退出才会停止程序。
        </p>
        <button
          className="danger-button"
          disabled={!service.desktop}
          onClick={onQuitRequest}
        >
          <Power size={15} />
          保存并退出
        </button>
      </div>
    </Panel>
  );
}
