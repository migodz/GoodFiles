import {
  type FocusEvent,
  type KeyboardEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
} from "react";

interface Props {
  className?: string | undefined;
  "data-large"?: boolean | undefined;
  children: ReactNode;
}

const buttonsOf = (group: HTMLElement | null) => [...(group?.querySelectorAll("button") ?? [])];

/** Buttons that are one stop of the Tab key. The left and right arrows go from one to the next. */
export function KeyGroup({ children, ...rest }: Props) {
  const group = useRef<HTMLSpanElement>(null);
  const last = useRef<Element>(null);

  const mark = () => {
    const buttons = buttonsOf(group.current);
    const stop = buttons.find((button) => button === last.current) ?? buttons[0];
    for (const button of buttons) button.tabIndex = button === stop ? 0 : -1;
  };
  // After every drawing, because there may be other buttons.
  useLayoutEffect(mark);

  const onFocus = (event: FocusEvent) => {
    last.current = event.target;
    mark();
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!by || event.altKey || event.ctrlKey || event.shiftKey) return;
    const buttons = buttonsOf(group.current);
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    event.preventDefault();
    buttons[Math.min(Math.max(at + by, 0), buttons.length - 1)]?.focus();
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: moves between the buttons inside
    <span ref={group} {...rest} onFocus={onFocus} onKeyDown={onKeyDown}>
      {children}
    </span>
  );
}
