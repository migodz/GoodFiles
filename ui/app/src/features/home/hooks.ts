import tokens from "@goodfiles/tokens/tokens.json";
import { type RefObject, useEffect, useLayoutEffect, useState } from "react";

/** What takes longer is worth saying that it is still on its way. */
export const PATIENCE_MS = Number.parseInt(tokens.delay.progress, 10);

/** Width of the content, `0` until it is measured before the first drawing. */
export function useWidth(element: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const box = element.current;
    if (!box) return;
    setWidth(box.clientWidth);
    const resized = new ResizeObserver(() => setWidth(box.clientWidth));
    resized.observe(box);
    return () => resized.disconnect();
  }, [element]);
  return width;
}

/** Whether so much time has gone since the first drawing. */
export function useAfter(ms: number): boolean {
  const [over, setOver] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setOver(true), ms);
    return () => clearTimeout(timer);
  }, [ms]);
  return over;
}
