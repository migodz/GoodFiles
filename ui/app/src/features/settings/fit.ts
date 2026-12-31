// Shortens the names in a text until all of it fits, so that what stands around them can be read.
import { type RefObject, useLayoutEffect, useState } from "react";
import { flushSync } from "react-dom";
import { widthIn } from "./cut";

/** The text with names of at most `room` letters, see `shortName`. */
type Say = (room: number) => string;

/** With less than this, a name says nothing. */
const LEAST = 8;
const MOST = 400;

/** `widthOf` measures a text. */
export function fit(say: Say, width: number, widthOf: (text: string) => number): string {
  const fits = (text: string) => widthOf(text) <= width;
  const whole = say(Number.POSITIVE_INFINITY);
  if (fits(whole)) return whole;
  let [room, over] = [LEAST, MOST];
  while (over - room > 1) {
    const middle = Math.floor((room + over) / 2);
    if (fits(say(middle))) room = middle;
    else over = middle;
  }
  return say(room);
}

/** Changes with the width of an element, before that is on screen. */
export function useWidth(box: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    if (!box.current) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) flushSync(() => setWidth(entry.contentRect.width));
    });
    observer.observe(box.current);
    return () => observer.disconnect();
  }, [box]);
  return width;
}

/**
 * What fits into an element, or `null` when that is all of it. `whole` is the text in full. It is
 * measured again when `room` changes, so that not every row of a list needs an observer.
 */
export function useFitted(
  box: RefObject<HTMLElement | null>,
  whole: string,
  say: Say,
  room: unknown,
): string | null {
  const [fitted, setFitted] = useState<{ whole: string; text: string } | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `say` changes with the whole text
  useLayoutEffect(() => {
    if (!box.current) return;
    const measure = widthIn(box.current);
    // Digits of the same width are as wide as a zero, which the canvas does not know.
    const widthOf = (text: string) => measure(text.replace(/\d/g, "0"));
    // Not all of it, because the browser rounds.
    const text = fit(say, box.current.clientWidth - 1, widthOf);
    // Most texts fit, and are not drawn a second time.
    setFitted(text === whole ? null : { whole, text });
  }, [box, whole, room]);
  return fitted?.whole === whole ? fitted.text : null;
}
