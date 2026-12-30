import { type DialogProps, Dialog as KitDialog, ScrollArea } from "@goodfiles/kit";
import { type KeyboardEvent, type ReactNode, useRef } from "react";
import css from "./dialog.module.css";

interface Props extends Omit<DialogProps, "bare"> {
  /** Takes the place of the title, which is then only read out. What follows it scrolls. */
  header?: ReactNode;
  /** Between a dialog with a header and its buttons, and always in sight. */
  notice?: ReactNode;
  /** Sets `--dialog-top`, `--dialog-gap` and `--dialog-line`, where the design is tighter. */
  className?: string | undefined;
  /** Of the whole dialog, buttons included. */
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
}

/** The dialog of the kit, with what some of the dialogs for files need besides. */
export function Dialog({ header, notice, className = "", onKeyDown, children, ...props }: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: hears the keys of the dialog inside
    <div
      className={`${css.keys} ${className}`}
      onKeyDown={(event) => !event.nativeEvent.isComposing && onKeyDown?.(event)}
    >
      {header ? (
        <KitDialog {...props} bare>
          {header}
          <ScrollArea scroller={scroller} className={css.content}>
            {children}
          </ScrollArea>
          {notice}
        </KitDialog>
      ) : (
        <KitDialog {...props}>{children}</KitDialog>
      )}
    </div>
  );
}
