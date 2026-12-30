// The tags that exist, in the order in which they are shown everywhere.
import type { Tag, TagChange } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "./bridge";

interface Tags {
  tags: readonly Tag[];
  /** False until the host has answered. */
  loaded: boolean;
}

export const useTags = create<Tags>(() => ({ tags: [], loaded: false }));

/** `undefined` for a tag that does not exist, or not any more. */
export const useTag = (id: string | null): Tag | undefined =>
  useTags(({ tags }) => tags.find((tag) => tag.id === id));

/** Changes on their way to the host. What it reports until then is older than the screen. */
let changing = 0;
let last: Promise<unknown> = Promise.resolve();

export async function loadTags(): Promise<void> {
  const { tags } = await call("library.tags");
  if (changing === 0) useTags.setState({ tags, loaded: true });
}

export function followTags(): void {
  on("library.changed", ({ tags }) => {
    // The list on screen stays when it cannot be read again.
    if (tags) loadTags().catch(() => undefined);
  });
  loadTags().catch(() => undefined);
}

/** Shows the change at once, one after the other. After a failure, everything is as it was. */
async function send(
  change: () => Promise<TagChange>,
  tags: readonly Tag[],
): Promise<string | null> {
  useTags.setState({ tags });
  changing += 1;
  const own = last.then(change);
  last = own.catch(() => undefined);
  try {
    return (await own).change;
  } finally {
    changing -= 1;
    if (changing === 0) await loadTags().catch(() => undefined);
  }
}

/** Those that are missing are deleted. Returns what `library.revertTags` undoes. */
export const setTags = (tags: readonly Tag[]): Promise<string | null> =>
  send(() => call("library.setTags", { tags: [...tags] }), tags);

export const mergeTags = (from: string, into: string): Promise<string | null> =>
  send(
    () => call("library.mergeTags", { from, into }),
    useTags.getState().tags.filter(({ id }) => id !== from),
  );
