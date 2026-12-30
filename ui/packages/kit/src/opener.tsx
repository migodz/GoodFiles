import {
  Fragment,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  useRef,
  useState,
} from "react";
import { ignoreHeldKey } from "./button";
import { closeAt, hasClosed } from "./floating";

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

let count = 0;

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
  const [opened, setOpened] = useState<(Opened & { key: number }) | null>(null);
  const closed = useRef(false);
  const open = (event: { currentTarget: HTMLElement }, byKey: boolean) => {
    if (event.currentTarget.ariaDisabled === "true") return;
    // What still fades out does not become the new one.
    count += 1;
    setOpened({ anchor: event.currentTarget, byKey, key: count });
  };
  const trigger: Trigger = {
    "aria-haspopup": kind,
    "aria-expanded": opened !== null,
    // With a second press, what is open has closed itself by now.
    onPointerDown: (event) => {
      closed.current = hasClosed(event.nativeEvent, event.currentTarget);
      if (event.button === 0 && event.pointerType === "mouse" && !closed.current)
        open(event, false);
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
      if (pointerType === "mouse") return;
      if (pointerType !== "") return closed.current ? undefined : open(event, false);
      if (!closeAt(event.currentTarget)) open(event, true);
    },
  };
  return (
    <>
      {children(trigger)}
      {opened && (
        <Fragment key={opened.key}>
          {content({ ...opened, onClose: () => setOpened(null) })}
        </Fragment>
      )}
    </>
  );
}
