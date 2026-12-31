import { openOnTop } from "@goodfiles/kit";
import { type ReactNode, useEffect, useRef } from "react";
import { create } from "zustand";
import { useText } from "../../core/environment";
import { keepFocus } from "../../core/focus";
import css from "./floating-sidebar.module.css";

/** In narrow windows the sidebar floats above the page and closes after use. */
export const useFloating = create<{ open: boolean }>(() => ({ open: false }));
export const closeFloating = (): void => useFloating.setState({ open: false });

export function FloatingSidebar({ children }: { children: ReactNode }) {
  const { t } = useText();
  const { open } = useFloating();
  const dialog = useRef<HTMLDialogElement>(null);

  // The dialog keeps the focus inside, closes on Esc and returns the focus.
  useEffect(() => {
    const element = dialog.current;
    if (!open || !element) return;
    const close = openOnTop(element);
    element.querySelector<HTMLElement>("[aria-current]")?.focus();
    return close;
  }, [open]);
  // A window that becomes wide shows the sidebar beside the page instead.
  useEffect(
    () => () => {
      if (useFloating.getState().open) keepFocus();
      closeFloating();
    },
    [],
  );

  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: Esc closes a dialog
    <dialog
      ref={dialog}
      className={css.dialog}
      aria-label={t("frame.sidebar")}
      onClose={closeFloating}
      onClick={(event) => event.target === event.currentTarget && closeFloating()}
    >
      {children}
    </dialog>
  );
}
