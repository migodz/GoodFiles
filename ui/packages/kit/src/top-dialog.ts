// Which dialog is on top. Apart from `Dialog`, so that what is there from the start can use it
// without the rest.

/** Open ones, the last on top. */
let open: readonly HTMLDialogElement[] = [];
type Watcher = (top: HTMLDialogElement | null) => void;
const watchers = new Set<Watcher>();
const setOpen = (next: readonly HTMLDialogElement[]) => {
  open = next;
  for (const changed of watchers) changed(open.at(-1) ?? null);
};

/**
 * Tells which dialog is on top, now and after every change, before the keyboard goes back from
 * one that closes. Nothing outside it answers to the mouse, so what must stay usable while it is
 * open, such as a notice, has to be drawn inside it. Returns how to stop that.
 */
export function watchTopDialog(changed: Watcher): () => void {
  watchers.add(changed);
  changed(open.at(-1) ?? null);
  return () => watchers.delete(changed);
}

/** What had the keyboard before each dialog was opened. */
const origins = new WeakMap<Element, Element | null>();

/** Shows a dialog on top of the others. Returns what closes it and gives the keyboard back. */
export function openOnTop(dialog: HTMLDialogElement): () => void {
  origins.set(dialog, document.activeElement);
  dialog.showModal();
  setOpen([...open, dialog]);
  return () => {
    setOpen(open.filter((each) => each !== dialog));
    dialog.close();
    // The browser does the same, but not when the page takes the dialog away, and not when the
    // one below was closed first.
    let before = origins.get(dialog);
    for (;;) {
      const closed: Element | null | undefined = before?.closest("dialog:not([open])");
      if (!closed) break;
      before = origins.get(closed);
    }
    if (before instanceof HTMLElement) before.focus({ preventScroll: true });
  };
}

/** For one that the browser has closed although it wants to stay. */
export function showAgain(dialog: HTMLDialogElement): void {
  dialog.showModal();
  setOpen(open);
}
