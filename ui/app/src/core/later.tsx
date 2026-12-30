// Parts of the interface that are read after the start, so that the window appears sooner.
import { type ComponentType, useLayoutEffect, useState } from "react";
import { showError } from "./notice";

/** Each reads one part that nobody has asked for yet. */
const waiting = new Set<() => Promise<unknown>>();

/**
 * A component whose code is read in a quiet moment after the start, see `readAhead`, or when it
 * is first shown if that comes sooner. Until it is there, it shows nothing.
 *
 *     const ConflictDialog = later(() => import("./conflict-dialog").then((m) => m.ConflictDialog));
 *
 * Works for pages, slots, folder views and pages of the settings. A component that is always
 * there but mostly shows nothing, such as a dialog, needs a small part that decides:
 *
 *     const Overlay = () => useConflicts((state) => state.open) && <ConflictDialog />;
 *
 * Not for what people type into at once, such as the command bar: keys that are pressed while a
 * part is read are lost.
 */
// `Suspense` would keep a part that is there after 10 ms back for 300 ms.
export function later<P extends object>(load: () => Promise<ComponentType<P>>): ComponentType<P> {
  let found: ComponentType<P> | undefined;
  let reading: Promise<unknown> | undefined;
  const read = () => {
    waiting.delete(read);
    reading ??= load().then(
      (component) => {
        found = component;
      },
      (error: unknown) => {
        // The next time that it is shown, it is read again.
        reading = undefined;
        throw error;
      },
    );
    return reading;
  };
  waiting.add(read);

  // biome-ignore lint/correctness/noComponentHookFactories: `later` is called once for each part
  return function Later(props: P) {
    const [Component, show] = useState(() => found);
    useLayoutEffect(() => {
      if (Component) return;
      let gone = false;
      const release = holdKeys();
      read().then(
        // The keys are held until the part is on the page, not only until it is read.
        () => gone || show(() => found),
        (error: unknown) => {
          release();
          showError(error);
        },
      );
      return () => {
        gone = true;
        release();
      };
    }, [Component]);
    return Component ? <Component {...props} /> : null;
  };
}

/**
 * Keeps keys from the page behind a part that is about to appear: an Enter that is meant for a
 * dialog must not open a file.
 */
function holdKeys(): () => void {
  const hold = (event: KeyboardEvent) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  addEventListener("keydown", hold, { capture: true });
  return () => removeEventListener("keydown", hold, { capture: true });
}

/**
 * Reads all parts, one in each quiet moment, so that dialogs and menus open at once. Parts that
 * these bring along are read as well. What fails is read again when it is shown.
 */
export function readAhead(quiet: (then: () => void) => void = requestIdleCallback): void {
  const next = () => {
    const [read] = waiting;
    if (!read) return;
    read()
      .catch(() => undefined)
      .then(() => quiet(next));
  };
  quiet(next);
}
