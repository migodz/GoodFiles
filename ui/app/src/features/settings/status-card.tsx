import type { ReactNode } from "react";
import css from "./status-card.module.css";

interface Props {
  /** Leads a search result to it. */
  id?: string;
  icon: ReactNode;
  tone?: "success" | "danger" | undefined;
  title: string | undefined;
  /** One or two lines below the title. */
  summary?: ReactNode;
  /**
   * Read out whenever it becomes another one. Without numbers that move on, which would be read
   * out again and again.
   */
  spoken?: string | undefined;
  /** What can be done about it. */
  children?: ReactNode;
}

/** How something stands as a whole, at the top of a page of the settings. */
export function StatusCard({ id, icon, tone, title, summary, spoken, children }: Props) {
  return (
    // Can take the keyboard when a button on it is gone.
    <div id={id} tabIndex={-1} className={css.card}>
      <span className={css.icon} data-tone={tone} aria-hidden="true">
        {icon}
      </span>
      <div className={css.text}>
        <p className={css.title}>{title}</p>
        {summary && <p className={css.summary}>{summary}</p>}
      </div>
      <span role="status" className={css.spoken}>
        {spoken}
      </span>
      {children}
    </div>
  );
}
