import {
  type KeyboardEvent,
  type MouseEventHandler,
  type PointerEvent,
  type ReactNode,
  type RefObject,
  useCallback,
  useLayoutEffect,
  useRef,
} from "react";
import css from "./scroll-area.module.css";

interface Props {
  /** Receives the element that scrolls. */
  scroller: RefObject<HTMLDivElement | null>;
  className?: string | undefined;
  onMouseDown?: MouseEventHandler;
  /** The reader scrolls, with the mouse, by touch or with a key that nothing else has used. */
  onReaderScroll?: () => void;
  children: ReactNode;
}

const MIN_THUMB = 36;

const SCROLL_KEYS = /^(ArrowUp|ArrowDown|PageUp|PageDown|Home|End| )$/;

function scrollsWithKey(event: KeyboardEvent): boolean {
  if (event.defaultPrevented || event.altKey || !SCROLL_KEYS.test(event.key)) return false;
  // The space bar presses a button.
  return event.key !== " " || !(event.target as Element).closest("button");
}

/**
 * Scrolls its content and draws its own scroll bar. The browser moves the picture before the
 * page can draw when its own bar is dragged, which shows blank space in long lists. Here the
 * position changes on the page's side, so rows and position always appear together. The wheel
 * and touch keep the browser's own scrolling.
 */
export function ScrollArea(props: Props) {
  const { scroller, className, onMouseDown, onReaderScroll, children } = props;
  const bar = useRef<HTMLDivElement>(null);
  const thumb = useRef<HTMLDivElement>(null);
  /** Distance from the top of the thumb to the pointer while dragging. */
  const grip = useRef<number | null>(null);

  const measure = useCallback(() => {
    const track = bar.current?.clientHeight ?? 0;
    const { clientHeight = 0, scrollHeight = 0 } = scroller.current ?? {};
    const size = Math.max(MIN_THUMB, (track * clientHeight) / Math.max(scrollHeight, 1));
    return { size, travel: track - size, range: scrollHeight - clientHeight };
  }, [scroller]);

  const update = useCallback(() => {
    const view = scroller.current;
    if (!view || !bar.current || !thumb.current) return;
    // It has no height while it is hidden.
    bar.current.hidden = view.scrollHeight <= view.clientHeight;
    const { size, travel, range } = measure();
    thumb.current.style.height = `${size}px`;
    thumb.current.style.transform = `translateY(${range > 0 ? (travel * view.scrollTop) / range : 0}px)`;
  }, [scroller, measure]);

  const observer = useRef<ResizeObserver>(null);
  useLayoutEffect(() => {
    const view = scroller.current;
    if (!view) return;
    const sizes = new ResizeObserver(update);
    observer.current = sizes;
    sizes.observe(view);
    // Content can come later, without a drawing of this component.
    const added = new MutationObserver(() => {
      for (const child of view.children) sizes.observe(child);
      update();
    });
    added.observe(view, { childList: true });
    view.addEventListener("scroll", update, { passive: true });
    return () => {
      sizes.disconnect();
      added.disconnect();
      view.removeEventListener("scroll", update);
    };
  }, [scroller, update]);

  // After every drawing, because the content may have changed.
  useLayoutEffect(() => {
    for (const child of scroller.current?.children ?? []) observer.current?.observe(child);
    update();
  });

  const drag = (event: PointerEvent) => {
    const view = scroller.current;
    if (grip.current === null || !view || !bar.current) return;
    const { travel, range } = measure();
    const top = event.clientY - bar.current.getBoundingClientRect().top - grip.current;
    view.scrollTop = travel > 0 ? (top / travel) * range : 0;
  };
  const start = (event: PointerEvent) => {
    if (event.button !== 0 || !thumb.current) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    const box = thumb.current.getBoundingClientRect();
    const inside = event.clientY >= box.top && event.clientY <= box.bottom;
    // A press beside the thumb brings the thumb to the pointer.
    grip.current = inside ? event.clientY - box.top : box.height / 2;
    scroller.current?.toggleAttribute("data-dragged", true);
    onReaderScroll?.();
    drag(event);
  };
  const stop = () => {
    grip.current = null;
    scroller.current?.removeAttribute("data-dragged");
  };

  return (
    <div className={css.area}>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: a press beside the items clears the selection, which has a key as well */}
      <div
        ref={scroller}
        data-scroll-area
        className={`${css.scroller} ${className ?? ""}`}
        onMouseDown={onMouseDown}
        // With Ctrl it changes the size of the page.
        onWheel={(event) => !event.ctrlKey && onReaderScroll?.()}
        onTouchMove={onReaderScroll}
        onKeyDown={(event) => scrollsWithKey(event) && onReaderScroll?.()}
        // The middle button starts to scroll by moving the mouse.
        onPointerDown={(event) => event.button === 1 && onReaderScroll?.()}
      >
        {children}
      </div>
      {/* For the pointer only: the content has its own keys. */}
      <div
        ref={bar}
        aria-hidden="true"
        className={css.bar}
        onPointerDown={start}
        onPointerMove={drag}
        onPointerUp={stop}
        onLostPointerCapture={stop}
      >
        <div ref={thumb} className={css.thumb} />
      </div>
    </div>
  );
}
