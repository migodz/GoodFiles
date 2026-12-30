import { memo, type ReactNode, useCallback, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import css from "./virtual-rows.module.css";

/** Scrolls once for each new object: a row into view, or to a position. */
export type Reveal = { row: number } | { top: number };

interface Props {
  count: number;
  rowHeight: number;
  /**
   * Draws a row from data that is already in memory. Keep the function stable between
   * renders, and change it when row contents change.
   */
  renderRow: (index: number) => ReactNode;
  reveal?: Reveal | null;
  /** Pixels drawn above and below the visible part. */
  overscan?: number;
}

/**
 * The `ScrollArea` around the rows, which may contain other content above them. Looked up in
 * the document because a ref of an outer element is still empty when the rows first appear.
 */
const scrollerOf = (rows: HTMLElement | null) =>
  rows?.closest<HTMLElement>("[data-scroll-area]") ?? null;

interface Range {
  first: number;
  /** Number of elements in use. It depends on the window only, not on the position. */
  slots: number;
}

/**
 * Draws only the rows near the visible part. Rows that leave are reused for rows that enter,
 * so scrolling creates and moves no elements.
 */
export function VirtualRows({ count, rowHeight, renderRow, reveal, overscan = 800 }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState<Range>({ first: 0, slots: 0 });

  const update = useCallback(() => {
    const view = scrollerOf(box.current);
    const rows = box.current;
    if (!view || !rows) return;
    const top = view.getBoundingClientRect().top - rows.getBoundingClientRect().top;
    const first = Math.max(0, Math.floor((top - overscan) / rowHeight));
    const slots = Math.ceil((view.clientHeight + 2 * overscan) / rowHeight) + 1;
    setRange((now) => (now.first === first && now.slots === slots ? now : { first, slots }));
  }, [rowHeight, overscan]);

  useLayoutEffect(() => {
    const view = scrollerOf(box.current);
    if (!view) return;
    update();
    // Within the event, so that rows appear in the same frame as the new position.
    const scrolled = () => flushSync(update);
    const resized = new ResizeObserver(scrolled);
    resized.observe(view);
    view.addEventListener("scroll", scrolled, { passive: true });
    return () => {
      resized.disconnect();
      view.removeEventListener("scroll", scrolled);
    };
  }, [update]);

  useLayoutEffect(() => {
    const view = scrollerOf(box.current);
    const rows = box.current;
    if (!reveal || !view || !rows) return;
    if ("top" in reveal) {
      view.scrollTop = reveal.top;
      return;
    }
    const viewTop = view.getBoundingClientRect().top;
    const top = rows.getBoundingClientRect().top + reveal.row * rowHeight - viewTop;
    const bottom = top + rowHeight;
    // The first row also shows what stands above the list.
    if (reveal.row === 0) view.scrollTop = 0;
    else if (top < 0) view.scrollTop += top;
    else if (bottom > view.clientHeight) view.scrollTop += bottom - view.clientHeight;
  }, [reveal, rowHeight]);

  const { first, slots } = range;
  const rows: ReactNode[] = [];
  // In the order of the elements, not of the rows: a row that enters takes the element of the
  // row that left, and the others stay as they are.
  for (let slot = 0; slot < slots; slot++) {
    const index = first + ((((slot - first) % slots) + slots) % slots);
    if (index < count) {
      rows.push(<Row key={slot} index={index} top={index * rowHeight} renderRow={renderRow} />);
    }
  }
  return (
    <div ref={box} role="presentation" className={css.rows} style={{ height: count * rowHeight }}>
      {rows}
    </div>
  );
}

const Row = memo(function Row(props: {
  index: number;
  top: number;
  renderRow: (index: number) => ReactNode;
}) {
  return (
    <div
      role="presentation"
      className={css.row}
      style={{ transform: `translateY(${props.top}px)` }}
    >
      {props.renderRow(props.index)}
    </div>
  );
});
