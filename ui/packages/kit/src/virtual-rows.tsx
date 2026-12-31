import {
  memo,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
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
  /** Is always drawn, for example because the keyboard is there. */
  keep?: number | undefined;
  /** Pixels drawn above and below the visible part, once the first picture is on screen. */
  overscan?: number;
}

/**
 * The `ScrollArea` around the rows, which may contain other content above them. Looked up in
 * the document because a ref of an outer element is still empty when the rows first appear.
 */
const scrollerOf = (rows: HTMLElement | null) =>
  rows?.closest<HTMLElement>("[data-scroll-area]") ?? null;

interface Drawn {
  first: number;
  /**
   * Row of each element. Their number depends on the window only, not on the position, and a
   * row always has the same element, so that no row is ever drawn twice.
   */
  rows: readonly number[];
  /** Rows outside the visible part are still those of an earlier position. */
  partial: boolean;
}

/** Without a jump for this long, the rows around the visible part are drawn too. */
const SETTLED_MS = 100;

/**
 * Draws only the rows near the visible part. Rows that leave are reused for rows that enter,
 * so scrolling creates and moves no elements. `--covered-top` and
 * `--covered-bottom` of the `ScrollArea` tell in pixels how much of it is covered by content
 * that stays in place. Not `scroll-padding-top`: with it, the
 * browser scrolls when that content itself receives the keyboard. With another `key` for other
 * content, only the visible rows have to be drawn before that content appears. The same is
 * true when the page jumps: dragging the scroll bar does so in every frame. The wheel and touch
 * keep the rows around, because there the browser moves the picture before the page can draw.
 */
export function VirtualRows(props: Props) {
  const { count, rowHeight, renderRow, reveal, keep, overscan = 800 } = props;
  const box = useRef<HTMLDivElement>(null);
  const [drawn, setDrawn] = useState<Drawn>({ first: 0, rows: [], partial: false });
  const latest = useRef(drawn);
  /** The page has just set the position itself. */
  const jumping = useRef(false);
  const settled = useRef<ReturnType<typeof setTimeout>>(undefined);
  /** Rows above the visible part, with fractions. Below zero while other content is visible. */
  const above = useRef(0);
  const height = useRef(rowHeight);
  const revealed = useRef<Reveal>(null);
  const [margin, setMargin] = useState(0);

  const update = useCallback(
    (settling = false) => {
      const view = scrollerOf(box.current);
      const rows = box.current;
      if (!view || !rows) return;
      const top = view.getBoundingClientRect().top - rows.getBoundingClientRect().top;
      above.current = top / rowHeight;
      const first = Math.max(0, Math.floor((top - margin) / rowHeight));
      const slots = Math.ceil((view.clientHeight + 2 * margin) / rowHeight) + 1;
      const now = latest.current;
      const same = now.rows.length === slots;
      const jumps = jumping.current || view.hasAttribute("data-dragged");
      jumping.current = false;
      // Small steps of the same drag do not end it, or one frame would draw all the others.
      const far = now.partial || Math.abs(first - now.first) * rowHeight > margin;
      const partial = !settling && same && jumps && far;
      clearTimeout(settled.current);
      if (partial) settled.current = setTimeout(() => update(true), SETTLED_MS);
      if (same && now.first === first && !partial && !now.partial) return;
      const from = Math.floor(top / rowHeight);
      const to = (top + view.clientHeight) / rowHeight;
      const rowIn = (_: unknown, slot: number) => {
        const row = first + ((((slot - first) % slots) + slots) % slots);
        return partial && (row < from || row > to) ? (now.rows[slot] ?? row) : row;
      };
      latest.current = { first, rows: Array.from({ length: slots }, rowIn), partial };
      setDrawn(latest.current);
    },
    [rowHeight, margin],
  );
  useEffect(() => () => clearTimeout(settled.current), []);

  useLayoutEffect(() => {
    const view = scrollerOf(box.current);
    if (!view) return;
    if (height.current !== rowHeight && box.current && above.current > 0) {
      // The same row stays at the top when rows become higher or lower.
      const top = box.current.getBoundingClientRect().top - view.getBoundingClientRect().top;
      view.scrollTop += top + above.current * rowHeight;
    }
    height.current = rowHeight;
    // Within the event, so that rows appear in the same frame as the new position.
    const scrolled = () => flushSync(() => update());
    const resized = new ResizeObserver(scrolled);
    resized.observe(view);
    view.addEventListener("scroll", scrolled, { passive: true });
    return () => {
      resized.disconnect();
      view.removeEventListener("scroll", scrolled);
    };
  }, [update, rowHeight]);

  useLayoutEffect(() => {
    const view = scrollerOf(box.current);
    const rows = box.current;
    if (!reveal || reveal === revealed.current || !view || !rows) return;
    revealed.current = reveal;
    const before = view.scrollTop;
    const scrollTo = (position: number) => {
      view.scrollTop = position;
      if (view.scrollTop !== before) jumping.current = true;
    };
    if ("top" in reveal) return scrollTo(reveal.top);
    const style = getComputedStyle(view);
    const covered = (edge: string) =>
      Number.parseFloat(style.getPropertyValue(`--covered-${edge}`)) || 0;
    const [from, to] = [covered("top"), view.clientHeight - covered("bottom")];
    const viewTop = view.getBoundingClientRect().top;
    const top = rows.getBoundingClientRect().top + reveal.row * rowHeight - viewTop;
    const bottom = top + rowHeight;
    // The first row also shows what stands above the list.
    if (reveal.row === 0) scrollTo(0);
    else if (top < from) scrollTo(before + top - from);
    else if (bottom > to) scrollTo(before + bottom - to);
  }, [reveal, rowHeight]);

  // The effects above come first, so that only rows at the final position are drawn.
  useLayoutEffect(() => update(), [update]);

  useEffect(() => {
    // The frame with the visible rows is finished when the message arrives.
    const finished = new MessageChannel();
    finished.port1.onmessage = () => setMargin(overscan);
    const frame = requestAnimationFrame(() => finished.port2.postMessage(null));
    return () => {
      cancelAnimationFrame(frame);
      finished.port1.close();
    };
  }, [overscan]);

  return (
    <div ref={box} role="presentation" className={css.rows} style={{ height: count * rowHeight }}>
      {/* In the order of the elements, not of the rows: a row that enters takes the element of
          the row that left, and the others stay as they are. */}
      {drawn.rows.map(
        (index, slot) =>
          index < count && (
            // biome-ignore lint/suspicious/noArrayIndexKey: the elements are what stays
            <Row key={slot} index={index} top={index * rowHeight} renderRow={renderRow} />
          ),
      )}
      {keep !== undefined && keep < count && !drawn.rows.includes(keep) && (
        <Row index={keep} top={keep * rowHeight} renderRow={renderRow} />
      )}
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
