import { Settings2 } from "lucide-react";
import { version } from "../package.json";
import { navigation } from "./navigation";
import type { Page } from "./types";

export function Sidebar({
  page,
  onNavigate,
}: {
  page: Page;
  onNavigate: (page: Page) => void;
}) {
  return (
    <aside className="sidebar" data-window-drag-blank>
      <div className="sidebar-dock" data-window-drag-blank>
        <a
          className="brand"
          href="#"
          onClick={(e) => {
            e.preventDefault();
            onNavigate("overview");
          }}
        >
          <img
            className="brand-mark-icon"
            src="/static/svg/logo_monitor.svg"
            alt=""
          />
          <span className="brand-copy">
            FlowDesk<small>Input, clarified</small>
          </span>
        </a>
        <nav aria-label="主导航">
          {navigation.map((n) => (
            <button
              key={n.id}
              aria-label={n.label}
              className={page === n.id ? "active" : ""}
              onClick={() => onNavigate(n.id)}
              aria-current={page === n.id ? "page" : undefined}
            >
              <n.icon size={17} />
              <span>{n.label}</span>
              {page === n.id && <i />}
            </button>
          ))}
        </nav>
      </div>
      <div className="sidebar-bottom" data-window-drag-blank>
        <button
          className={"settings-nav " + (page === "settings" ? "active" : "")}
          onClick={() => onNavigate("settings")}
        >
          <Settings2 size={17} />
          <span>偏好设置</span>
          <i />
        </button>
        <div className="version">
          <span>FLOWDESK DESKTOP</span>
          <b>v{version}</b>
        </div>
      </div>
    </aside>
  );
}
