import { navigationEntry } from "./navigation";
import type { Page } from "./types";

export function PageHeading({ page }: { page: Page }) {
  const navLabel =
    page === "settings" ? "偏好设置" : navigationEntry(page)?.label;
  return (
    <div className="page-heading" data-window-drag-blank>
      <div>
        <span className="eyebrow">
          {page === "overview"
            ? "YOUR INPUT, IN PERSPECTIVE"
            : (navigationEntry(page)?.en.toUpperCase() ?? "PREFERENCES")}
        </span>
        <h1>{page === "overview" ? "输入之间，看见你的节奏。" : navLabel}</h1>
        <p>
          {page === "overview"
            ? "从每一次敲击与点击，发现更清晰的工作习惯。"
            : page === "timeline"
              ? "在 24 小时时间带里回看应用泳道、输入强度、会议、待办、任务会话与网络日总量。"
              : page === "reports"
                ? "按需生成并冻结周报/月报快照，让周回顾决定与统计并排呈现，可打印与导出。"
                : page === "analytics"
                  ? "不止是计数，让时间、趋势与输入结构一起说话。"
                  : page === "keyboard"
                    ? "查看完整键位、数字小键盘、功能区和鼠标热力分布。"
                    : page === "apps"
                      ? "哪些应用承载了你的输入？用真实活动看清工作分布。"
                      : page === "foreground"
                        ? "应用处于前台的时间——不要求输入，看完就读懂你的屏幕时间。"
                        : page === "network"
                          ? "每日上传与下载总量——低频读取网卡累计字节，只留每天一行。"
                          : page === "sessions"
                            ? "以输入活动划分会话，回看一天中的连续工作片段。"
                            : page === "todos"
                              ? "与统计并排放的本地清单——只存本机，不记录输入内容。"
                              : "把工作台调整成你喜欢的样子。"}
        </p>
      </div>
    </div>
  );
}
