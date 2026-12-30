import {
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  useRef,
  useState,
} from "react";
import { ignoreHeldKey } from "./button";

/** Goes on the button that opens something. */
export interface Trigger {
  "aria-haspopup": "menu" | "listbox" | "dialog";
  "aria-expanded": boolean;
  onPointerDown: (event: PointerEvent<HTMLElement>) => void;
  onMouseDown: (event: MouseEvent<HTMLElement>) => void;
  onKeyDown: (event: KeyboardEvent<HTMLElement>) => void;
  onClick: (event: MouseEvent<HTMLElement>) => void;
}

interface Opened {
  anchor: Element;
  byKey: boolean;
}

interface Props {
  kind: Trigger["aria-haspopup"];
  /** The button. */
  children: (trigger: Trigger) => ReactNode;
  /** What it opens. */
  content: (opened: Opened & { onClose: () => void }) => ReactNode;
}

/**
 * Opens with the press of the mouse, not when it is let go, so that one movement can open a menu
 * and choose from it.
 */
export function Opener({ kind, children, content }: Props) {
  const [opened, setOpened] = useState<Opened | null>(null);
  const wasOpen = useRef(false);
  const open = (event: { currentTarget: HTMLElement }, byKey: boolean) => {
    if (event.currentTarget.ariaDisabled === "true") return;
    setOpened({ anchor: event.currentTarget, byKey });
  };
  const trigger: Trigger = {
    "aria-haspopup": kind,
    "aria-expanded": opened !== null,
    // With a second press, what is open closes itself.
    onPointerDown: (event) => {
      wasOpen.current = opened !== null;
      if (event.button === 0 && event.pointerType === "mouse" && !opened) open(event, false);
    },
    // The keyboard goes to what opens, and afterwards back to where it was before.
    onMouseDown: (event) => event.preventDefault(),
    onKeyDown: (event) => {
      ignoreHeldKey(event);
      const up = event.key === "ArrowUp" && kind === "listbox";
      const down = event.key === "ArrowDown" && kind !== "dialog";
      if ((!up && !down) || event.ctrlKey || (event.altKey && kind !== "listbox")) return;
      event.preventDefault();
      event.stopPropagation();
      open(event, true);
    },
    // From the keyboard, a finger or a screen reader.
    onClick: (event) => {
      const { pointerType } = event.nativeEvent as globalThis.PointerEvent;
      const byKey = pointerType === "";
      // It may have been closed while the finger was still down.
      if (pointerType !== "mouse" && !opened && (byKey || !wasOpen.current)) open(event, byKey);
    },
  };
  return (
    <>
      {children(trigger)}
      {opened && content({ ...opened, onClose: () => setOpened(null) })}
    </>
  );
}
