import type { ItemRef } from "@goodfiles/contracts";
import { useEffect, useState } from "react";
import { call } from "../../core/bridge";

let last = 0;

/**
 * Size with everything inside, `undefined` until that is known. Without items, it stops
 * adding up and keeps what it has. A list must stay the same object while it is the same.
 */
export function useTotal(items: ItemRef | readonly ItemRef[] | null): number | undefined {
  const [total, setTotal] = useState<number>();
  useEffect(() => {
    if (!items) return;
    const measure = ++last;
    let wanted = true;
    const all = "kind" in items ? [items] : [...items];
    call("browse.measure", { measure, items: all }).then(
      ({ bytes }) => {
        if (wanted) setTotal(bytes);
        wanted = false;
      },
      () => undefined,
    );
    return () => {
      if (wanted) call("browse.stopMeasure", { measure }).catch(() => undefined);
      wanted = false;
    };
  }, [items]);
  return total;
}
