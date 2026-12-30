import type { Icon } from "@phosphor-icons/react";
import type { ReactNode } from "react";
import css from "./empty-state.module.css";

interface Props {
  icon?: Icon;
  /** A drawing in place of the icon, such as `FolderArt`. */
  art?: ReactNode;
  title: string;
  children?: ReactNode;
  /** Buttons for what can be done next. */
  actions?: ReactNode;
  /** Small print, for example an error code. */
  note?: ReactNode;
  /** Announced at once by screen readers. */
  alert?: boolean;
}

/** Fills a page that has nothing to show and says why. */
export function EmptyState(props: Props) {
  const { icon: Glyph, art, title, children, actions, note, alert } = props;
  return (
    <div role={alert ? "alert" : undefined} className={css.state}>
      {art}
      {Glyph && (
        <span className={css.badge}>
          <Glyph size={34} aria-hidden />
        </span>
      )}
      <h2 className={css.title}>{title}</h2>
      {children && <p className={css.text}>{children}</p>}
      {actions && <div className={css.actions}>{actions}</div>}
      {note && <p className={css.note}>{note}</p>}
    </div>
  );
}

/** Large empty folder. */
export function FolderArt() {
  return (
    <span className={css.folder}>
      <svg width="196" height="134" viewBox="0 0 196 134" aria-hidden="true">
        <defs>
          <linearGradient id="gf-folder-art" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="var(--folder-back-top)" />
            <stop offset="1" stopColor="var(--folder-back-bottom)" />
          </linearGradient>
        </defs>
        <path
          fill="url(#gf-folder-art)"
          d="M0 13Q0 0 13 0H62.7C72.5 0 73.5 11.4 83.3 11.4H183Q196 11.4 196 24.4V121Q196 134 183 134H13Q0 134 0 121Z"
        />
      </svg>
      <span className={css.front} />
    </span>
  );
}
