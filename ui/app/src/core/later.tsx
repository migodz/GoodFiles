// Code that is read after the start, so that the window appears sooner: `later` for components,
// `laterRun` for commands and `laterIcons` for their icons.
import type { Icon, IconProps } from "@phosphor-icons/react";
import {
  type ComponentType,
  forwardRef,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useState,
} from "react";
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
function partOf<T>(load: () => Promise<T>): Part<T> {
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
 * Works for pages, slots and folder views. A component that is always there but mostly shows
 * nothing, such as a dialog, needs a small part that decides:
 *
 *     const Overlay = () => useConflicts((state) => state.open) && <ConflictDialog />;
 *
 * `failed` runs when it cannot be read, after the person was told. It closes what is open, so
 * that opening it once more tries again, and nothing appears by surprise. Pages have none.
 *
 * Not for what people type into at once, such as the command bar: keys that are pressed while a
 * part is read are lost. Nor for a dialog that opens by itself, for example when a name is taken:
 * read it first, make sure that it is still wanted, and open it then.
 */
// `Suspense` would keep a part that is there after 10 ms back for 300 ms.
export function later<P extends object>(
  load: () => Promise<ComponentType<P>>,
  failed?: () => void,
): (props: P) => ReactNode {
  const part = partOf(load);
  // biome-ignore lint/correctness/noComponentHookFactories: `later` is called once for each part
  return function Later(props) {
    const [Component, show] = useState(() => part.found);
    useLayoutEffect(() => {
      if (Component) return;
      // The keys are held until the part is on the page, not only until it is read.
      return whenRead(
        part,
        (found) => show(() => found),
        (error) => {
          showError(error);
          if (failed) failed();
          // A page stays open: what comes late is still better than nothing.
          else
            part.read().then(
              (found) => show(() => found),
              () => undefined,
            );
        },
      );
    }, [Component]);
    return Component ? <Component {...props} /> : null;
  };
}

/**
 * What a command does, read later. `target` runs at once, within the key press, and returns
 * everything that the command works on, such as the selected items and the folder: while the
 * rest is read, both can change. `load` gets nothing else, and must not look for itself.
 *
 *     run: laterRun(() => import("./actions").then((m) => m.moveToRecycleBin), selectedItems)
 */
export function laterRun<T>(
  load: () => Promise<(target: NoInfer<T>) => unknown>,
  target: () => T,
): () => Promise<void> {
  const part = partOf(load);
  return async () => {
    const chosen = target();
    let run = part.found;
    if (!run) {
      let release: (() => void) | undefined;
      run = await new Promise<(target: T) => unknown>((resolve, reject) => {
        release = whenRead(part, resolve, reject);
      }).finally(() => release?.());
    }
    await run(chosen);
  };
}

/**
 * Icons that are read later, for commands that only menus and the command bar show. `icons.ts`
 * passes them on: `export { Copy, Scissors } from "@phosphor-icons/react";`. Until they are
 * there, their place stays empty.
 *
 *     const icon = laterIcons(() => import("./icons"));
 *     … icon: icon("Scissors")
 */
export function laterIcons<M extends { [K in keyof M]: Icon }>(
  load: () => Promise<M>,
): (name: keyof M) => Icon {
  const part = partOf(load);
  return (name) =>
    // biome-ignore lint/correctness/noComponentHookFactories: called once for each icon
    forwardRef<SVGSVGElement, IconProps>(function LaterIcon(props, ref) {
      const [icons, show] = useState(part.found);
      useEffect(() => {
        if (icons) return;
        let gone = false;
        part.read().then(
          (found) => gone || show(found),
          // The command has a name as well. The next one that is shown tries again.
          () => undefined,
        );
        return () => {
          gone = true;
        };
      }, [icons]);
      const Found: Icon | undefined = icons?.[name];
      const { size = "1em", className } = props;
      return Found ? (
        <Found ref={ref} {...props} />
      ) : (
        <svg ref={ref} width={size} height={size} className={className} aria-hidden />
      );
    });
}

/** Reading takes a few milliseconds. When something is wrong, the window must not stay locked. */
const LONGEST = 1000;

/**
 * Tells once when the part was read, or that it cannot be read or takes too long. Until the
 * result is called or that is told, keys do not reach the page: an Enter that is meant for a
 * dialog must not open a file behind it. What is typed into a field goes on.
 */
function whenRead<T>(
  part: Part<T>,
  done: (found: T) => void,
  failed: (error: unknown) => void,
): () => void {
  const hold = (event: KeyboardEvent) => {
    if (isTyping(event)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  addEventListener("keydown", hold, { capture: true });
  let over = false;
  const end = () => {
    over = true;
    clearTimeout(timer);
    removeEventListener("keydown", hold, { capture: true });
  };
  const fail = (error: unknown) => {
    if (over) return;
    end();
    failed(error);
  };
  const timer = setTimeout(() => fail(new Error("Reading took too long")), LONGEST);
  part.read().then((found) => {
    if (over) return;
    clearTimeout(timer);
    done(found);
  }, fail);
  return end;
}

/**
 * Only text: the files have the keyboard in a hidden field, where Enter, Delete and Space are
 * commands.
 */
const isTyping = ({ target, key, ctrlKey, altKey, metaKey, isComposing }: KeyboardEvent) =>
  target instanceof Element &&
  target.matches("input, textarea, [contenteditable]") &&
  (isComposing ||
    key === "Process" ||
    (key.length === 1 && key !== " " && !ctrlKey && !altKey && !metaKey));

/**
 * Reads all parts, one in each quiet moment, so that dialogs and menus open at once. Parts that
 * are added afterwards are read as well. What fails is read again when it is needed.
 */
export function readAhead(quiet: (then: () => void) => void = whenQuiet): void {
  if (quiet === whenQuiet) watchUse();
  let isFirst = true;
  const next = () => {
    const [read] = waiting;
    if (!read) {
      if (isFirst) mark("ui:read-ahead");
      isFirst = false;
      goOn = () => {
        goOn = undefined;
        quiet(next);
      };
      return;
    }
    read()
      // Told when it is needed.
      .catch(() => undefined)
      .then(() => quiet(next));
  };
  quiet(next);
}

const QUIET = 200;
let lastUse = Number.NEGATIVE_INFINITY;

function watchUse(): void {
  const used = () => {
    lastUse = performance.now();
  };
  for (const event of ["scroll", "wheel", "keydown", "pointerdown", "pointermove"]) {
    addEventListener(event, used, { capture: true, passive: true });
  }
}

/** Reading can take a frame or two, so not while somebody scrolls, types or moves the mouse. */
function whenQuiet(then: () => void): void {
  requestIdleCallback(() => {
    if (performance.now() - lastUse > QUIET) then();
    else setTimeout(() => whenQuiet(then), QUIET);
  });
}
