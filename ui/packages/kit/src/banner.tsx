import type { Icon } from "@phosphor-icons/react";
import type { ReactNode } from "react";
import css from "./banner.module.css";

interface Props {
  icon: Icon;
  title: string;
  /** What it means for the content beside it. */
  children?: ReactNode;
  /** One button for what can be done. */
  actions?: ReactNode;
  tone?: "neutral" | "warning";
  /** Announced at once by screen readers. */
  alert?: boolean;
}

/** Says something about the content that it stands beside, for as long as it is true. */
export function Banner(props: Props) {
  const { icon: Glyph, title, children, actions, tone = "neutral", alert } = props;
  return (
    <div role={alert ? "alert" : undefined} className={css.banner} data-tone={tone}>
      <Glyph className={css.icon} size={22} aria-hidden />
      <div className={css.text}>
        <strong className={css.title}>{title}</strong>
        {children && <p className={css.detail}>{children}</p>}
      </div>
      {actions}
    </div>
  );
}
