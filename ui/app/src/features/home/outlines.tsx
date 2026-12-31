import type { ReactNode } from "react";
import css from "./outlines.module.css";

/** Stands for a picture or some words that are still on their way. */
export function Block(props: {
  /** Its size, without which it is as high as small letters. */
  className?: string | undefined;
  width?: number | string;
  /** Takes the height of a line of text. */
  line?: boolean;
}) {
  const { className = "", width, line } = props;
  return (
    <span
      className={`${css.block} ${className}`}
      data-line={line || undefined}
      style={width === undefined ? undefined : { width }}
    />
  );
}

interface Props {
  count: number;
  className: string | undefined;
  /** Enough time has gone before they are drawn, so they do not wait themselves. */
  waited?: boolean;
  /** Of every card. */
  each: string | undefined;
  /** What a card is made of. */
  children: ReactNode;
}

/** Stand where the cards will be. They can only be seen when those take long. */
export function Outlines({ count, className, waited, each, children }: Props) {
  return (
    <div
      className={`${css.outlines} ${className}`}
      data-waited={waited || undefined}
      aria-hidden="true"
    >
      {Array.from({ length: count }, (_, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same
        <div key={index} className={`${css.pulse} ${each}`}>
          {children}
        </div>
      ))}
    </div>
  );
}
