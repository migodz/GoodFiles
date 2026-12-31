import { useEffect, useState } from "react";
import { call, HostError } from "../../core/bridge";
import { askUntil } from "../../core/requests";
import { oneAtATime } from "./one-at-a-time";
import { useSettingsWindow } from "./store";

/** How many items a folder has. `missing` is one that cannot be found now. */
type Counted = { items: number } | "missing";

/** A number is good for this long. */
const KEPT_MS = 5 * 60_000;
/** From the last time, to be shown until it is counted again. */
const known = new Map<string, { counted: Counted; at: number }>();
/** The disk has to read all of a folder for this. A server that is slow holds up only others. */
const onDisk = oneAtATime();
const onNetwork = oneAtATime();

/** `undefined` when there is nothing new, or when `left` comes first. */
export async function countItems(path: string, left: AbortSignal): Promise<Counted | undefined> {
  const before = known.get(path);
  const isNew = before && performance.now() - before.at < KEPT_MS;
  if (isNew && before.counted !== "missing") return undefined;
  const next = path.startsWith("\\\\") ? onNetwork : onDisk;
  const counted = await next(async (): Promise<Counted | undefined> => {
    if (left.aborted) return undefined;
    try {
      const { files, folders } = await askUntil(
        left,
        (measure) => call("browse.measure", { measure, items: [{ kind: "path", path }] }),
        (measure) => call("browse.stopMeasure", { measure }),
      );
      return { items: files + folders };
    } catch (error) {
      const code = error instanceof HostError ? error.info.code : "internal";
      // Without the number the row says all that matters.
      return code === "notFound" || code === "offline" ? "missing" : undefined;
    }
  });
  if (counted && !left.aborted) known.set(path, { counted, at: performance.now() });
  return left.aborted ? undefined : counted;
}

/** `undefined` until everything in the folder is counted. */
export function useItemCount(path: string): Counted | undefined {
  const [counted, setCounted] = useState(() => known.get(path)?.counted);
  // The page stays below the other one, where nobody sees the number.
  const covered = useSettingsWindow((state) => state.subpage !== null);
  useEffect(() => {
    if (covered) return;
    const left = new AbortController();
    void countItems(path, left.signal).then((found) => found && setCounted(found));
    return () => left.abort();
  }, [path, covered]);
  return counted;
}
