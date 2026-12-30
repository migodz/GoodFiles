// The frame of a page without files of a folder, until core provides one for every page.
import { ScrollArea } from "@goodfiles/kit";
import { Fragment, type ReactNode, type RefObject, useRef } from "react";
import { CommandButton } from "../../core/command-items";
import { useText } from "../../core/environment";
import { navigate, type Place } from "../../core/navigation";
import css from "./page.module.css";

interface Props {
  title: string;
  /** Before the title, such as the color of a tag. */
  mark?: ReactNode;
  /** Beside the title, for example how many there are. */
  summary?: ReactNode;
  /** Buttons at the right end of the title. */
  actions?: ReactNode;
  description?: ReactNode;
  /** Pages above this one in the path. */
  parents?: readonly { label: string; place: Place }[];
  /** The last step of the path, when that is not the title. */
  here?: string;
  /** For content that scrolls itself into view or draws only what can be seen. */
  scroller?: RefObject<HTMLDivElement | null>;
  /** Column headings stay at the top while the rows below them move. */
  headings?: boolean;
  /** Stands below the content and does not scroll. */
  footer?: ReactNode;
  /** A panel on the right, beside the content. */
  aside?: ReactNode;
  children: ReactNode;
}

export function Page(props: Props) {
  const { title, summary, actions, description, parents = [], footer, aside, children } = props;
  const { t } = useText();
  const own = useRef<HTMLDivElement>(null);
  return (
    <div
      className={css.page}
      data-aside={aside !== undefined || undefined}
      data-footer={Boolean(footer) || undefined}
      data-headings={props.headings || undefined}
    >
      <div className={css.toolbar}>
        <CommandButton command="frame.back" />
        <CommandButton command="frame.forward" />
        <nav className={css.path} aria-label={t("operations.path")}>
          {parents.map(({ label, place }) => (
            <Fragment key={JSON.stringify(place)}>
              <button type="button" onClick={() => navigate.to(place)}>
                {label}
              </button>
              <span aria-hidden="true">/</span>
            </Fragment>
          ))}
          <span aria-current="page" className={css.here}>
            {props.here ?? title}
          </span>
        </nav>
      </div>
      <ScrollArea scroller={props.scroller ?? own} className={css.scroller}>
        <header className={css.head}>
          <h1 className={css.title}>
            {props.mark && <span className={css.mark}>{props.mark}</span>}
            {title}
          </h1>
          <span className={css.summary} role="status">
            {summary}
          </span>
          {actions && <div className={css.actions}>{actions}</div>}
        </header>
        {description && <p className={css.description}>{description}</p>}
        {children}
      </ScrollArea>
      {footer}
      {aside && <aside className={css.aside}>{aside}</aside>}
    </div>
  );
}
