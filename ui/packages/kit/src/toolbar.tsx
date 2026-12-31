import { type KeyboardEvent, type ReactNode, useCallback, useLayoutEffect, useRef } from "react";

interface Props {
  label: string;
  className?: string | undefined;
  children: ReactNode;
}

/** Moving a slider or writing needs the arrow keys, so these are stops of their own. */
const buttonsIn = (bar: HTMLElement) =>
  [...bar.querySelectorAll<HTMLElement>("button, a[href]")].filter((each) =>
    each.checkVisibility({ visibilityProperty: true }),
  );

/**
 * Buttons in a row that are one stop for Tab. The arrow keys, Home and End go from one to the
 * next without pressing it.
 */
export function Toolbar({ label, className, children }: Props) {
  const bar = useRef<HTMLDivElement>(null);
  /** The button that had the keyboard last. */
  const last = useRef<HTMLElement>(null);

  const setStop = useCallback(() => {
    if (!bar.current) return;
    const buttons = buttonsIn(bar.current);
    const stop =
      buttons.find((each) => each === last.current) ??
      buttons.find((each) => each.ariaPressed === "true") ??
      buttons[0];
    for (const each of buttons) each.tabIndex = each === stop ? 0 : -1;
  }, []);
  useLayoutEffect(() => {
    if (!bar.current) return;
    setStop();
    // A part of it can be drawn on its own, such as a button of another feature.
    const observer = new MutationObserver(setStop);
    observer.observe(bar.current, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [setStop]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.shiftKey) return;
    const buttons = buttonsIn(event.currentTarget);
    const at = buttons.indexOf(event.target as HTMLElement);
    if (at < 0) return;
    const next = {
      ArrowRight: at + 1,
      ArrowLeft: at - 1,
      Home: 0,
      End: buttons.length - 1,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    buttons[next]?.focus();
  };
  return (
    <div
      ref={bar}
      role="toolbar"
      aria-label={label}
      className={className}
      onKeyDown={onKeyDown}
      onFocus={(event) => {
        if (!buttonsIn(event.currentTarget).includes(event.target)) return;
        last.current = event.target;
        setStop();
      }}
    >
      {children}
    </div>
  );
}
