import { Activity, ChevronRight, Info } from "lucide-react";
import type { ReactNode, Ref } from "react";
import { showTipFor } from "../tip";

export function Panel({
  title,
  eyebrow,
  hint,
  action,
  children,
  className = "",
}: {
  title: string;
  eyebrow?: string;
  /** Optional explanation shown in the shared .fg-tip hover popup. */
  hint?: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={"panel " + className}>
      <div className="panel-heading">
        <div>
          {eyebrow && <span className="eyebrow">{eyebrow}</span>}
          <div className="panel-title-row" data-tip={hint || undefined}>
            <h2>{title}</h2>
            {hint && (
              <button
                type="button"
                className="panel-hint"
                aria-label={`${title}说明`}
                onClick={(event) => showTipFor(event.currentTarget)}
              >
                <Info size={13} aria-hidden="true" />
              </button>
            )}
          </div>
        </div>
        {action}
      </div>
      {children}
    </section>
  );
}
/** "低 — 高" heat legend strip; ref receives live-count patching root. */
export function HeatScale({ ref }: { ref?: Ref<HTMLSpanElement> }) {
  return (
    <span className="heat-scale" aria-label="热度从低到高" ref={ref}>
      低 <i /> 高
    </span>
  );
}

export function Empty({
  text = "这个时段还没有记录",
  detail,
}: {
  text?: string;
  detail?: string;
}) {
  return (
    <div className="empty">
      <Activity size={28} />
      <p>{text}</p>
      {detail && <small>{detail}</small>}
    </div>
  );
}
export function Note({ children }: { children: ReactNode }) {
  return (
    <div className="note">
      <Info size={15} />
      <span>{children}</span>
    </div>
  );
}
export function ViewLink({
  onClick,
  children,
}: {
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button className="text-button" onClick={onClick}>
      {children}
      <ChevronRight size={14} />
    </button>
  );
}
