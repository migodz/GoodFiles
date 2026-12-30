import type { ItemRef, Measured } from "@goodfiles/contracts";
import { useEffect, useState } from "react";
import { call, on } from "../../core/bridge";

let last = 0;

interface Sum {
  /** What has been counted so far. */
  sum: Measured;
  complete: boolean;
}

/**
 * Counts items with everything inside, `undefined` until something is known. Without items,
 * it stops counting and keeps what it has. A list must stay the same object while it is the
 * same.
 */
export function useMeasured(items: ItemRef | readonly ItemRef[] | null): Sum | undefined {
  const [found, setFound] = useState<Sum>();
  useEffect(() => {
    if (!items) return;
    const measure = ++last;
    let wanted = true;
    const all = "kind" in items ? [items] : [...items];
    const stop = on("browse.measureProgress", (sum) => {
      if (wanted && sum.measure === measure) setFound({ sum, complete: false });
    });
    call("browse.measure", { measure, items: all }).then(
      (sum) => {
        if (wanted) setFound({ sum, complete: true });
        wanted = false;
      },
      () => undefined,
    );
    return () => {
      stop();
      if (wanted) call("browse.stopMeasure", { measure }).catch(() => undefined);
      wanted = false;
    };
  }, [items]);
  return found;
}

/** The size alone, `undefined` until all of it is known. */
export function useTotal(items: ItemRef | readonly ItemRef[] | null): number | undefined {
  const found = useMeasured(items);
  return found?.complete ? found.sum.bytes : undefined;
}
