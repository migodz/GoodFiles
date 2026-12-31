// Code that is read after the start, so that the window appears sooner: `later` for components,
// `laterRun` for commands and `Feature.icons` for the icons of commands.
import { type ComponentType, type ReactNode, useLayoutEffect, useState } from "react";
import { showError } from "./notice";
import { mark } from "./perf";

interface Part<T> {
  /** Nothing before it was read. */
  found?: T;
  read: () => Promise<T>;
}

/** Each reads one part that nobody has asked for yet. */
const waiting = new Set<() => Promise<unknown>>();

/** Set while all is read, to go on when another part is added. */
let goOn: (() => void) | undefined;

/** Is read in a quiet moment after the start, or when it is needed if that comes sooner. */
export function partOf<T>(load: () => Promise<T>): Part<T> {
  let reading: Promise<T> | undefined;
  const read = () => {
    waiting.delete(read);
    reading ??= load().then(
      (found) => {
        part.found = found;
        return found;
      },
      (error: unknown) => {
        // The next time that it is needed, it is read again.
        reading = undefined;
        throw error;
      },
    );
    return reading;
  };
  const part: Part<T> = { read };
  waiting.add(read);
  goOn?.();
  return part;
}

/**
 * A component that is read later. Until it is there, it shows nothing.
 *
 *     const ConflictDialog = later(
 *       () => import("./conflict-dialog").then((m) => m.ConflictDialog),
 *       closeConflicts,
 *     );
 *
 * Works for pages, slots, folder views and pages of the settings. A component that is always
 * there but mostly shows nothing, such as a dialog, needs a small part that decides:
 *
 *     const Overlay = () => useConflicts((state) => state.open) && <ConflictDialog />;
 *
 * `failed` runs when it cannot be read, after the person was told. It closes what is open, so
 * that opening it once more tries again.
 *
 * Not for what people type into at once, such as the command bar: keys that are pressed while a
 * part is read are lost.
 */
// `Suspense` would keep a part that is there after 10 ms back for 300 ms.
export function later<P extends object>(
  load: () => Promise<ComponentType<P>>,
  failed?: () => void,
): (props: P) => ReactNode {
  const part = partOf(load);
  // biome-ignore lint/correctness/noComponentHookFactories: `later` is called once for each part
  return function Later(props: P) {
    const [Component, show] = useState(() => part.found);
    useLayoutEffect(() => {
      if (Component) return;
      let gone = false;
      // An Enter that is meant for a dialog must not open a file behind it. What is typed into a
      // field goes on.
      const release = hold(["keydown"], ({ target }) => !isTextField(target));
      part.read().then(
        // The keys are held until the part is on the page, not only until it is read.
        (found) => gone || show(() => found),
        (error: unknown) => {
          release();
          if (gone) return;
          showError(error);
          failed?.();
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
 * What a command does, read later: `run: laterRun(() => import("./actions").then((m) => m.paste))`.
 * Once it is there, it runs at once, within the key press. Until then, keys and the mouse do
 * nothing, so that the selection is still the one that the command was meant for.
 */
export function laterRun<A extends unknown[]>(
  load: () => Promise<(...args: A) => unknown>,
): (...args: A) => Promise<void> {
  const part = partOf(load);
  /** While one is about to run, the same command does not run again. */
  let busy = false;
  return async (...args) => {
    if (part.found) {
      await part.found(...args);
      return;
    }
    if (busy) return;
    busy = true;
    let late = false;
    const release = hold(
      INPUT,
      () => true,
      () => {
        late = true;
      },
    );
    let result: unknown;
    try {
      const run = await part.read();
      // Something else can be selected by now.
      if (late) throw new Error("The command took too long to read");
      result = run(...args);
    } finally {
      release();
      busy = false;
    }
    await result;
  };
}

const INPUT = [
  "keydown",
  "pointerdown",
  "pointerup",
  "mousedown",
  "mouseup",
  "click",
  "dblclick",
  "contextmenu",
];

/** Reading takes a few milliseconds. When something is wrong, the window must not stay locked. */
const LONGEST_HOLD = 1000;

/** Keeps input from the page until the result is called, or for as long as it may take. */
function hold(
  types: readonly string[],
  which: (event: Event) => boolean,
  tooLong?: () => void,
): () => void {
  const stop = (event: Event) => {
    if (!which(event)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  for (const type of types) addEventListener(type, stop, { capture: true });
  const release = () => {
    clearTimeout(timer);
    for (const type of types) removeEventListener(type, stop, { capture: true });
  };
  const timer = setTimeout(() => {
    release();
    tooLong?.();
  }, LONGEST_HOLD);
  return release;
}

const isTextField = (target: EventTarget | null) =>
  target instanceof Element &&
  target.matches(
    "input:not([type='checkbox'], [type='radio'], [type='range']), textarea, [contenteditable]",
  );

/**
 * Reads all parts, one in each quiet moment, so that dialogs and menus open at once. Parts that
 * are added afterwards are read as well. What fails is read again when it is needed.
 */
export function readAhead(quiet: (then: () => void) => void = requestIdleCallback): void {
  const next = () => {
    const [read] = waiting;
    if (!read) {
      mark("read-ahead");
      goOn = () => {
        goOn = undefined;
        quiet(next);
      };
      return;
    }
    read()
      .catch(() => undefined)
      .then(() => quiet(next));
  };
  quiet(next);
}
