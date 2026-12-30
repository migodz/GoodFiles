// Stands in for the dialog of the kit until that is there, with the same properties.
import { firstField, keepTabInside, ScrollArea } from "@goodfiles/kit";
import { type KeyboardEvent, type ReactNode, useId, useLayoutEffect, useRef } from "react";
import css from "./dialog.module.css";

interface Props {
  open: boolean;
  title: string;
  description?: ReactNode;
  /** Takes the place of the title, which is then only read out. */
  header?: ReactNode;
  width: number;
  /** Has a height of its own instead of that of its content. */
  className?: string | undefined;
  /** Esc, and a press beside the dialog when that is allowed. */
  onClose: () => void;
  dismissable?: boolean;
  /** Buttons at the right end; the one that Enter presses has the type `submit`. */
  actions: ReactNode;
  /** At the left end of the buttons. */
  aside?: ReactNode;
  /** Above the buttons, and always in sight. */
  notice?: ReactNode;
  onSubmit: () => void;
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
  children?: ReactNode;
}

export function Dialog(props: Props) {
  const {
    open,
    title,
    description,
    header,
    width,
    className = "",
    children,
    actions,
    aside,
    notice,
  } = props;
  const { onClose, dismissable = false, onSubmit, onKeyDown } = props;
  const dialog = useRef<HTMLDialogElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const pressedOutside = useRef(false);
  const id = useId();

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!open) element?.close();
    else if (element && !element.open) {
      element.showModal();
      firstField(element)?.focus({ preventScroll: true });
    }
  }, [open]);

  const outside = (event: { target: unknown }) => event.target === dialog.current;
  return (
    <dialog
      ref={dialog}
      className={`${css.dialog} ${className}`}
      style={{ width }}
      aria-label={header ? title : undefined}
      aria-labelledby={header ? undefined : `${id}-title`}
      aria-describedby={description ? `${id}-description` : undefined}
      onCancel={(event) => {
        if (!outside(event)) return;
        event.preventDefault();
        onClose();
      }}
      // The browser closes it by itself when Esc is pressed twice.
      onClose={(event) => outside(event) && open && onClose()}
      onPointerDown={(event) => {
        pressedOutside.current = outside(event);
      }}
      onClick={(event) => dismissable && outside(event) && pressedOutside.current && onClose()}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        // Keys that are still held answer nothing.
        if (event.repeat && (event.key === "Enter" || event.key === "Escape")) {
          event.preventDefault();
          return;
        }
        onKeyDown?.(event);
        if (!event.defaultPrevented) keepTabInside(event);
      }}
    >
      <form
        className={css.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (open) onSubmit();
        }}
      >
        {header ?? (
          <header className={css.header}>
            <h2 id={`${id}-title`}>{title}</h2>
            {description && <div id={`${id}-description`}>{description}</div>}
          </header>
        )}
        {children && (
          <ScrollArea scroller={scroller} className={css.content}>
            {children}
          </ScrollArea>
        )}
        {notice}
        <footer className={css.footer}>
          <div className={css.aside}>{aside}</div>
          {actions}
        </footer>
      </form>
    </dialog>
  );
}
