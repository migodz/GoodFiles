import { type ReactNode, useLayoutEffect, useRef } from "react";
import { type Anchor, useFloating } from "./floating";
import floating from "./floating.module.css";
import css from "./popover.module.css";
import { firstField, keepTabInside } from "./tab-order";

interface Props {
  /** Read out when it opens. */
  label: string;
  anchor: Anchor;
  align?: "start" | "end";
  width?: number;
  /** Whether a key opened it: then its first control has the keyboard, else only a text field. */
  byKey: boolean;
  onClose: () => void;
  /** `close` fades it out before `onClose` is called. */
  children: ReactNode | ((close: () => void) => ReactNode);
}

/** A panel with controls beside the button that opened it, such as the conditions of a filter. */
export function Popover(props: Props) {
  const { label, anchor, align = "start", width, byKey, onClose, children } = props;
  const box = useRef<HTMLDivElement>(null);
  const close = useFloating(box, anchor, { side: "below", align, gap: 4 }, onClose);
  useLayoutEffect(() => {
    const first = box.current && firstField(box.current);
    if (byKey || first?.matches("input, textarea")) first?.focus({ preventScroll: true });
  }, [byKey]);
  return (
    <div
      ref={box}
      popover="manual"
      role="dialog"
      aria-label={label}
      tabIndex={-1}
      className={`${floating.floating} ${css.panel}`}
      style={{ width }}
      onKeyDown={(event) => {
        // The page behind gets none of them.
        event.stopPropagation();
        if (event.defaultPrevented || event.nativeEvent.isComposing) return;
        if (event.key !== "Escape") keepTabInside(event);
        else if (!event.repeat) close();
      }}
    >
      {typeof children === "function" ? children(close) : children}
    </div>
  );
}
