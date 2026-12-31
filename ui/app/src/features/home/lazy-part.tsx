import { type ComponentType, useEffect, useLayoutEffect, useState } from "react";
import { showError } from "../../core/notice";

/** A page, or a part of one, whose code is read when it is needed, or before that with `load`. */
export function lazyPart<P extends object>(read: () => Promise<ComponentType<P>>) {
  let Loaded: ComponentType<P> | null = null;
  let reading: Promise<void> | null = null;
  const load = (): Promise<void> => {
    reading ??= read().then(
      (part) => {
        Loaded = part;
      },
      (error) => {
        // The next one tries again.
        reading = null;
        throw error;
      },
    );
    return reading;
  };
  // biome-ignore lint/correctness/noComponentHookFactories: made once for every part
  const Part = (props: P) => {
    const [, setReady] = useState(Loaded !== null);
    // Without `lazy` of React, which waits longer before it shows what has arrived.
    useLayoutEffect(() => {
      if (!Loaded) load().then(() => setReady(true), showError);
    }, []);
    return Loaded && <Loaded {...props} />;
  };
  return { Part, load };
}

/** Reads the parts of a page while nothing else is to do, so that nobody waits for them. */
export function useLoadLater(parts: readonly { load: () => Promise<void> }[]): void {
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for every page
  useEffect(() => {
    const read = () => {
      for (const part of parts) part.load().catch(() => undefined);
    };
    const idle = requestIdleCallback(read, { timeout: 2000 });
    return () => cancelIdleCallback(idle);
  }, []);
}
