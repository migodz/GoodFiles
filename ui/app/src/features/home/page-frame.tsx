// The frame of a page that is not a folder, until the core has one for all of them.
import { ScrollArea } from "@goodfiles/kit";
import type { MouseEvent, ReactNode, RefObject } from "react";
import { CommandButton } from "../../core/command-items";
import { Announcer } from "./announcer";
import css from "./page-frame.module.css";

interface Props {
  title: string;
  /** Beside the title, for example how many there are. */
  summary?: ReactNode;
  scroller: RefObject<HTMLDivElement | null>;
  onMouseDown: (event: MouseEvent) => void;
  className?: string | undefined;
  children: ReactNode;
}

export function PageFrame({
  title,
  summary,
  scroller,
  onMouseDown,
  className = "",
  children,
}: Props) {
  return (
    <div className={css.page}>
      <div className={css.toolbar}>
        <CommandButton command="frame.back" />
        <CommandButton command="frame.forward" />
        <span className={css.here}>{title}</span>
      </div>
      <ScrollArea
        scroller={scroller}
        className={`${css.scroller} ${className}`}
        onMouseDown={onMouseDown}
      >
        <header className={css.head}>
          <h1 className={css.title}>{title}</h1>
          {summary}
        </header>
        {children}
      </ScrollArea>
      <Announcer />
    </div>
  );
}
