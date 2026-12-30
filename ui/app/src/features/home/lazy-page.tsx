import { type ComponentType, useLayoutEffect, useState } from "react";
import { showError } from "../../core/notice";

/** A page whose code is read when it is needed, or before that with `load`. */
export function lazyPage<P extends object>(read: () => Promise<ComponentType<P>>) {
  let Loaded: ComponentType<P> | null = null;
  let reading: Promise<void> | null = null;
  const load = (): Promise<void> => {
    reading ??= read().then(
      (page) => {
        Loaded = page;
      },
      (error) => {
        // The next one tries again.
        reading = null;
        throw error;
      },
    );
    return reading;
  };
  // biome-ignore lint/correctness/noComponentHookFactories: made once for every page
  const Page = (props: P) => {
    const [, setReady] = useState(Loaded !== null);
    // Without `lazy` of React, which waits longer before it shows what has arrived.
    useLayoutEffect(() => {
      if (!Loaded) load().then(() => setReady(true), showError);
    }, []);
    return Loaded && <Loaded {...props} />;
  };
  return { Page, load };
}
