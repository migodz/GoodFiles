// Which tags some items have, and changing that.
import type { Tag } from "@goodfiles/contracts";
import { useEffect, useState } from "react";
import { call, on } from "../../core/bridge";
import { showError, showNotice } from "../../core/notice";
import { undoable } from "./store";

/** Whether all of the items have a tag, only some, or none. */
export type Share = "all" | "some" | "none";

/** By tag, how many of the items have it. `null` until that is known. */
export type Counts = ReadonlyMap<string, number> | null;

const keyOf = (path: string) => path.toLowerCase();

export const shareOf = (counts: Counts, tag: string, items: number): Share => {
  const count = counts?.get(tag) ?? 0;
  return count === 0 ? "none" : count < items ? "some" : "all";
};

async function count(paths: readonly string[]): Promise<Counts> {
  const { items } = await call("library.records", { paths: [...paths] });
  const counts = new Map<string, number>();
  for (const { tags } of items) for (const tag of tags) counts.set(tag, (counts.get(tag) ?? 0) + 1);
  return counts;
}

/** Follows what other windows change, too. `paths` has to stay the same array. */
export function useAssigned(paths: readonly string[]) {
  const [counts, setCounts] = useState<Counts>(null);
  const [changing, setChanging] = useState(0);
  useEffect(() => {
    // What is on its way shows already, and what is read until then is older.
    if (changing > 0) return;
    let wanted = true;
    const read = () =>
      count(paths).then(
        (found) => wanted && setCounts(found),
        // The tags can still be given without it.
        () => wanted && setCounts((known) => known ?? new Map()),
      );
    void read();
    const own = new Set(paths.map(keyOf));
    const stop = on("library.changed", ({ tags, paths: changed, more }) => {
      if (tags || more || changed.some((path) => own.has(keyOf(path)))) void read();
    });
    return () => {
      wanted = false;
      stop();
    };
  }, [paths, changing]);

  /** Gives the tag to all of the items, or takes it from them. */
  const toggle = async (tag: Pick<Tag, "id" | "name">) => {
    const add = shareOf(counts, tag.id, paths.length) !== "all";
    setCounts((known) => new Map(known).set(tag.id, add ? paths.length : 0));
    setChanging((n) => n + 1);
    try {
      await assign(paths, tag, add);
    } catch (error) {
      showError(error);
    } finally {
      setChanging((n) => n - 1);
    }
  };
  return { counts, toggle };
}

export async function assign(
  paths: readonly string[],
  { id, name }: Pick<Tag, "id" | "name">,
  add: boolean,
): Promise<void> {
  const { change } = await call("library.assignTags", {
    paths: [...paths],
    add: add ? [id] : [],
    remove: add ? [] : [id],
  });
  if (change === null) return;
  const text = add ? "tags.tagged" : "tags.untagged";
  const values = { count: paths.length, tag: name };
  showNotice({ kind: "success", text, values, ...undoable(change) });
}
