import { useEffect, useState } from "react";
import { call, HostError } from "../../core/bridge";
import { oneAtATime } from "./one-at-a-time";

/** How many items a folder has. `missing` is one that cannot be found now. */
type Counted = { items: number } | "missing";

/** From the last time, to be shown until it is counted again. */
const known = new Map<string, Counted>();
/** The disk has to read all of a folder for this. */
const next = oneAtATime();
/** Other parts of the window number their own from 1. */
let last = 1_000_000;

async function count(path: string, measure: number): Promise<Counted | undefined> {
  try {
    const sum = await call("browse.measure", { measure, items: [{ kind: "path", path }] });
    return { items: sum.files + sum.folders };
  } catch (error) {
    const code = error instanceof HostError ? error.info.code : "internal";
    // Without the number the row says all that matters.
    return code === "notFound" || code === "offline" ? "missing" : undefined;
  }
}

/** `undefined` until everything in the folder is counted. */
export function useItemCount(path: string): Counted | undefined {
  const [counted, setCounted] = useState(() => known.get(path));
  useEffect(() => {
    let measure: number | null = null;
    let gone = false;
    void next(async () => {
      if (gone) return;
      last += 1;
      measure = last;
      const found = await count(path, measure);
      measure = null;
      if (gone || !found) return;
      known.set(path, found);
      setCounted(found);
    });
    return () => {
      gone = true;
      if (measure !== null) call("browse.stopMeasure", { measure }).catch(() => undefined);
    };
  }, [path]);
  return counted;
}
