// What many selected items have in common. There can be 100,000 of them, so it is worked out in
// parts, between which the interface can draw.
import type { RecycledItem } from "@goodfiles/contracts";
import { useEffect, useMemo, useState } from "react";
import { parentPath } from "../operations/paths";
import { extensionOf } from "../operations/type-name";

export interface Summary {
  size: number;
  /** How many folders they come from. */
  folders: number;
  /** One item of each type, in the order of the list. */
  types: readonly RecycledItem[];
  /** The first and the last deletion. */
  from: number;
  to: number;
  /** The name is used again where they were, and one of these names. */
  taken: number;
  takenName: string;
  /** The folder where they were is gone. */
  missing: number;
}

/** So many are read before anything is drawn, which takes about a millisecond. */
const PART = 2000;

/** Yields after every part, with what is known by then. */
export function* summarise(items: readonly RecycledItem[]): Generator<Summary> {
  const folders = new Set<string>();
  const types = new Map<string, RecycledItem>();
  const sum = { size: 0, from: Infinity, to: -Infinity, taken: 0, takenName: "", missing: 0 };
  const known = () => ({ ...sum, folders: folders.size, types: [...types.values()] });
  for (const [i, item] of items.entries()) {
    if (i > 0 && i % PART === 0) yield known();
    sum.size += item.size ?? 0;
    sum.from = Math.min(sum.from, item.deletedMs);
    sum.to = Math.max(sum.to, item.deletedMs);
    folders.add(parentPath(item.originalPath).toLowerCase());
    const type = item.kind === "folder" ? "\\" : extensionOf(item.name);
    if (!types.has(type)) types.set(type, item);
    if (item.nameTaken && ++sum.taken === 1) sum.takenName = item.name;
    if (!item.originalFolderExists) sum.missing++;
  }
  yield known();
}

/** `null` until all of them have been read. */
export function useSummary(items: readonly RecycledItem[]): Summary | null {
  const few = useMemo(
    () => (items.length <= PART ? (summarise(items).next().value ?? null) : null),
    [items],
  );
  const [read, setRead] = useState<{ items: typeof items; summary: Summary } | null>(null);
  useEffect(() => {
    if (items.length <= PART) return;
    const parts = summarise(items);
    let last: Summary;
    let timer: ReturnType<typeof setTimeout>;
    const go = () => {
      const { value, done } = parts.next();
      if (done) return setRead({ items, summary: last });
      last = value;
      timer = setTimeout(go);
    };
    timer = setTimeout(go);
    return () => clearTimeout(timer);
  }, [items]);
  return few ?? (read?.items === items ? read.summary : null);
}
