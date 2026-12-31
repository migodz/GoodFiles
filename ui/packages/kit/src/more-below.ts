import { type RefObject, useEffect, useState } from "react";

type Ref = RefObject<HTMLElement | null>;

/** Whether `end`, the last element of what scrolls, is still out of sight. */
export const useMoreBelow = (scroller: Ref, end: Ref) => useIsHidden(scroller, end);
/** Whether `start`, the first element of what scrolls, has gone out of sight. */
export const useMoreAbove = (scroller: Ref, start: Ref) => useIsHidden(scroller, start);

function useIsHidden(scroller: Ref, end: Ref): boolean {
  const [more, setMore] = useState(false);
  useEffect(() => {
    if (!end.current) return;
    const observer = new IntersectionObserver(
      ([entry]) => setMore(entry?.isIntersecting === false),
      { root: scroller.current },
    );
    observer.observe(end.current);
    return () => observer.disconnect();
  }, [scroller, end]);
  return more;
}
