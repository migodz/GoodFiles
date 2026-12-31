import { useCallback, useLayoutEffect, useRef } from "react";

/**
 * For controls that can go while they have the keyboard, which would then be lost. The result
 * goes on the element around them. `next` finds who gets the keyboard instead: `place` says in
 * which child of that element it was.
 */
export function useSuccessor<T extends HTMLElement>(
  next: (box: T, place: number) => HTMLElement | null | undefined,
) {
  const box = useRef<T | null>(null);
  const last = useRef<{ element: HTMLElement; place: number } | null>(null);
  // React says nothing about the focus that a dialog gives back while it closes.
  const ref = useCallback((element: T) => {
    const follow = ({ target }: FocusEvent) => {
      const place = [...element.children].findIndex((child) => child.contains(target as Node));
      last.current = { element: target as HTMLElement, place };
    };
    box.current = element;
    element.addEventListener("focusin", follow);
    return () => element.removeEventListener("focusin", follow);
  }, []);
  useLayoutEffect(() => {
    if (!last.current || last.current.element.isConnected) return;
    const { place } = last.current;
    last.current = null;
    if (box.current && document.activeElement === document.body) next(box.current, place)?.focus();
  });
  const onBlur = useCallback(() => {
    last.current = null;
  }, []);
  return { ref, onBlur };
}
