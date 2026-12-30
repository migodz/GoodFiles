import type { ItemRef, Measured } from "@goodfiles/contracts";
import { useEffect, useState } from "react";
import { call, on } from "../../core/bridge";
import { drawn, FEW } from "./pace";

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
    let asked = false;
    const stop = on("browse.measureProgress", (sum) => {
      if (wanted && sum.measure === measure) setFound({ sum, complete: false });
    });
    const ask = async () => {
      // A long message would hold up the dialog that shows the result.
      if (all.length > FEW) await drawn();
      if (!wanted) return;
      asked = true;
      const sum = await call("browse.measure", { measure, items: all });
      if (wanted) setFound({ sum, complete: true });
      wanted = false;
    };
    ask().catch(() => undefined);
    return () => {
      stop();
      if (wanted && asked) call("browse.stopMeasure", { measure }).catch(() => undefined);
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
