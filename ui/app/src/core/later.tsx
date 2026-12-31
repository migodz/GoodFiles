// Parts of the interface that are read after the start, so that the window appears sooner.
import type { Icon, IconProps } from "@phosphor-icons/react";
import { type ComponentType, type ReactNode, useLayoutEffect, useState } from "react";
import { showError } from "./notice";
import { mark } from "./perf";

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
export function later<P extends object>(
  load: () => Promise<ComponentType<P>>,
): (props: P) => ReactNode {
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
      const release = hold(["keydown"]);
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
 * What a command does, read like the parts above. Once it is there, it runs within the same key
 * press, so that it works on what is selected then. Until it is, neither keys nor the mouse can
 * select something else.
 *
 *     run: laterRun(() => import("./actions").then((m) => m.paste)),
 */
export function laterRun<F extends (...args: never[]) => unknown>(
  load: () => Promise<F>,
): (...args: Parameters<F>) => ReturnType<F> | Promise<Awaited<ReturnType<F>>> {
  type Result = ReturnType<F>;
  let found: F | undefined;
  let reading: Promise<F> | undefined;
  const read = () => {
    waiting.delete(read);
    reading ??= load().then(
      (run) => {
        found = run;
        return run;
      },
      (error: unknown) => {
        reading = undefined;
        throw error;
      },
    );
    return reading;
  };
  waiting.add(read);

  return (...args) => {
    if (found) return found(...args) as Result;
    const release = hold(["keydown", "pointerdown", "mousedown", "click", "contextmenu"]);
    return read()
      .finally(release)
      .then((run) => run(...args)) as Promise<Awaited<Result>>;
  };
}

/**
 * Keeps keys from the page behind a part that is about to appear: an Enter that is meant for a
 * dialog must not open a file. The same for the mouse while a command is read.
 */
function hold(types: readonly string[]): () => void {
  const stop = (event: Event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  for (const type of types) addEventListener(type, stop, { capture: true });
  return () => {
    for (const type of types) removeEventListener(type, stop, { capture: true });
  };
}

/**
 * Reads all parts, one in each quiet moment, so that dialogs and menus open at once. Parts that
 * these bring along are read as well. What fails is read again when it is shown.
 */
export function readAhead(quiet: (then: () => void) => void = requestIdleCallback): void {
  const next = () => {
    const [read] = waiting;
    if (!read) return mark("read-ahead");
    read()
      .catch(() => undefined)
      .then(() => quiet(next));
  };
  quiet(next);
}

/**
 * The icons of commands, which only menus and the command bar show: their place is empty for the
 * moment in which they are read.
 *
 *     const icon = laterIcons(() => import("./icons"));
 *     { id: "operations.cut", icon: icon("Scissors"), … }
 */
export function laterIcons<K extends string>(
  load: () => Promise<Record<K, Icon>>,
): (name: K) => Icon {
  let found: Record<K, Icon> | undefined;
  let reading: Promise<unknown> | undefined;
  const read = () => {
    waiting.delete(read);
    reading ??= load().then(
      (icons) => {
        found = icons;
      },
      (error: unknown) => {
        reading = undefined;
        throw error;
      },
    );
    return reading;
  };
  waiting.add(read);

  return (name) => {
    // biome-ignore lint/correctness/noComponentHookFactories: called once for each command
    function LaterIcon({ size = "1em", ...rest }: IconProps) {
      const [Drawn, show] = useState<Icon | undefined>(() => found?.[name]);
      useLayoutEffect(() => {
        if (!Drawn) read().then(() => show(() => found?.[name]), showError);
      }, [Drawn]);
      return Drawn ? (
        <Drawn size={size} {...rest} />
      ) : (
        <svg width={size} height={size} aria-hidden />
      );
    }
    return LaterIcon as Icon;
  };
}
