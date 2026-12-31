import {
  type RefObject,
  type SyntheticEvent,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
} from "react";
import { lastInput } from "./last-input";
import { play } from "./motion";
import { WRITTEN } from "./tab-order";

/** What something floats beside. A point is where the mouse was. */
export type Anchor = Element | { x: number; y: number };

export type Side = "below" | "right" | "point";

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

interface Size {
  width: number;
  height: number;
}

/** Kept free at the edges of the window. */
const EDGE = 8;

const clamp = (at: number, size: number, room: number) =>
  Math.max(EDGE, Math.min(at, room - EDGE - size));

/**
 * Where a box of this size goes: on the wanted side, or on the opposite one where only that has
 * room, and always inside the window. `gap` is negative where the two overlap.
 */
export function positionOf(
  anchor: Box,
  size: Size,
  room: Size,
  { side, align, gap }: { side: Side; align: "start" | "center" | "end"; gap: number },
): { x: number; y: number; turned: boolean } {
  if (side === "right") {
    const turned =
      anchor.right + gap + size.width > room.width - EDGE && anchor.left - gap - size.width >= EDGE;
    const x = turned ? anchor.left - gap - size.width : anchor.right + gap;
    return {
      x: clamp(x, size.width, room.width),
      y: clamp(anchor.top, size.height, room.height),
      turned,
    };
  }
  const turned =
    anchor.bottom + gap + size.height > room.height - EDGE &&
    anchor.top - gap - size.height >= EDGE;
  const y = turned ? anchor.top - gap - size.height : anchor.bottom + gap;
  const starts = {
    start: anchor.left,
    center: (anchor.left + anchor.right - size.width) / 2,
    end: anchor.right - size.width,
  };
  // Beside a point it opens to the left of it, instead of being pushed under the pointer.
  const left = side === "point" && anchor.left + size.width > room.width - EDGE;
  const x = left ? anchor.left - size.width : starts[align];
  return { x: clamp(x, size.width, room.width), y: clamp(y, size.height, room.height), turned };
}

export interface Placement {
  side: Side;
  align?: "start" | "center" | "end";
  gap?: number;
}

export const boxOf = (anchor: Anchor): Box =>
  anchor instanceof Element
    ? anchor.getBoundingClientRect()
    : { left: anchor.x, right: anchor.x, top: anchor.y, bottom: anchor.y };

/** Moves a box that is already drawn. Returns whether it is on the opposite side. */
export function placeAt(element: HTMLElement, box: Box, placement: Placement): boolean {
  const { side, align = "start", gap = 0 } = placement;
  // Not the size on screen, which an animation may change.
  const size = { width: element.offsetWidth, height: element.offsetHeight };
  const room = { width: innerWidth, height: innerHeight };
  const { x, y, turned } = positionOf(box, size, room, { side, align, gap });
  element.style.left = `${Math.round(x)}px`;
  element.style.top = `${Math.round(y)}px`;
  return turned;
}

/** Closes each one that is open, by what it floats beside. */
const openAt = new Map<Anchor, () => void>();
/**
 * When the press that closed each one last was made. One press can close several, one in the
 * other. The event itself would keep the elements that it was made on.
 */
const closedWith = new WeakMap<Anchor, number>();

/** Closes what is open beside a button. Returns whether there was something. */
export function closeAt(anchor: Anchor): boolean {
  const close = openAt.get(anchor);
  close?.();
  return close !== undefined;
}

/** Whether this press on a button has closed what was open beside it. */
export const hasClosed = (press: Event, anchor: Anchor): boolean =>
  closedWith.get(anchor) === press.timeStamp;

/**
 * Gives the keyboard back to where it was. The browser would show its ring also after the mouse
 * was used.
 */
export function giveBack(element: HTMLElement): void {
  // A text field always shows that it has the keyboard.
  const ring = lastInput.byKey || element.matches(WRITTEN);
  element.focus({ preventScroll: true, ...(!ring && { focusVisible: false }) });
}

/** Moves it when its content grows beyond the window. Returns how to stop that. */
export function keepInside(element: HTMLElement): () => void {
  const observer = new ResizeObserver(() => {
    const { bottom } = element.style;
    // One that opened upwards grows upwards, and down again only when there is no more room.
    if (bottom && element.offsetTop < EDGE) {
      const down = Number.parseFloat(bottom) - (EDGE - element.offsetTop);
      element.style.bottom = `${Math.max(EDGE, down)}px`;
      return;
    }
    const over = element.offsetTop + element.offsetHeight - (innerHeight - EDGE);
    if (over > 0) element.style.top = `${Math.max(EDGE, element.offsetTop - over)}px`;
  });
  observer.observe(element);
  return () => observer.disconnect();
}

/**
 * Shows an element with `popover="manual"` above everything else, gives it the keyboard, and
 * closes it with a press elsewhere. The returned function closes it: the keyboard goes back at
 * once to the button that opened it, or to where it was before a menu at a point, and
 * `onClosed` follows when the element has faded out.
 */
export function useFloating(
  ref: RefObject<HTMLElement | null>,
  anchor: Anchor,
  placement: Placement,
  onClosed: () => void,
): () => void {
  const state = useRef({ before: null as Element | null, closing: false, onClosed });
  useEffect(() => {
    state.current.onClosed = onClosed;
  }, [onClosed]);

  const close = useCallback(() => {
    const element = ref.current;
    if (!element || state.current.closing) return;
    state.current.closing = true;
    if (openAt.get(anchor) === close) openAt.delete(anchor);
    const { before } = state.current;
    const had = element.contains(document.activeElement);
    element.hidePopover();
    if (had && before instanceof HTMLElement) giveBack(before);
    const fading = element.getAnimations().map((animation) => animation.finished);
    void Promise.allSettled(fading).then(() => {
      // Whoever took it away may show another one by now, for example at the next right-click.
      if (element.isConnected) state.current.onClosed();
    });
  }, [ref, anchor]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: it stays where it opened
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    state.current.before = anchor instanceof Element ? anchor : document.activeElement;
    state.current.closing = false;
    openAt.set(anchor, close);
    element.showPopover();
    const turned = placeAt(element, boxOf(anchor), placement);
    if (turned && placement.side !== "right") {
      // It stays beside the anchor when its content gets smaller.
      element.style.bottom = `${innerHeight - element.offsetTop - element.offsetHeight}px`;
      element.style.top = "auto";
    }
    const from = placement.side === "point" ? 1 : 0.6;
    play(element, { opacity: from, translate: `0 ${turned ? 4 : -4}px` });
    element.focus({ preventScroll: true });

    const elsewhere = (event: Event) => {
      if (state.current.closing || element.contains(event.target as Node)) return;
      closedWith.set(anchor, event.timeStamp);
      close();
    };
    const options = { capture: true, passive: true };
    addEventListener("pointerdown", elsewhere, options);
    addEventListener("wheel", elsewhere, options);
    addEventListener("resize", close);
    addEventListener("blur", close);
    const release = keepInside(element);
    return () => {
      release();
      if (openAt.get(anchor) === close) openAt.delete(anchor);
      removeEventListener("pointerdown", elsewhere, options);
      removeEventListener("wheel", elsewhere, options);
      removeEventListener("resize", close);
      removeEventListener("blur", close);
    };
  }, []);

  return close;
}

const stop = (event: SyntheticEvent) => event.stopPropagation();

/** For what floats: a press in it is not one on the row or button that it belongs to. */
export const keepPresses = {
  onPointerDown: stop,
  onPointerUp: stop,
  onPointerMove: stop,
  onMouseDown: stop,
  onMouseUp: stop,
  onClick: stop,
  onDoubleClick: stop,
  onContextMenu: stop,
};
