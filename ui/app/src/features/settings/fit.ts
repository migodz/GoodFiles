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

/** What fits into an element, or `null` when that is all of it. `whole` is the text in full. */
export function useFitted(
  box: RefObject<HTMLElement | null>,
  whole: string,
  say: Say,
): string | null {
  const [fitted, setFitted] = useState({ whole, text: whole });
  // biome-ignore lint/correctness/useExhaustiveDependencies: `say` changes with the whole text
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    // It tells the width without another layout, and before the element is first on screen.
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const measure = widthIn(element);
      // Digits of the same width are as wide as a zero, which the canvas does not know.
      const widthOf = (text: string) => measure(text.replace(/\d/g, "0"));
      const text = fit(say, entry.contentRect.width - 1, widthOf);
      flushSync(() =>
        setFitted((now) => (now.whole === whole && now.text === text ? now : { whole, text })),
      );
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [box, whole]);
  return fitted.whole === whole && fitted.text !== whole ? fitted.text : null;
}
