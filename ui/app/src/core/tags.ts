// The tags that exist, in the order in which they are shown everywhere.
import type { Tag } from "@goodfiles/contracts";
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

/** Returns the same list when there is nothing to change in it. */
type Change = (tags: readonly Tag[]) => readonly Tag[];

/** As the host reported them last. */
let reported: readonly Tag[] = [];
/** On their way to the host. They show already. */
let waiting: readonly Change[] = [];
let last: Promise<unknown> = Promise.resolve();
/** Older answers are of no use. */
let reading = 0;

const draw = (): void =>
  useTags.setState({ tags: waiting.reduce<readonly Tag[]>((tags, next) => next(tags), reported) });

async function read(): Promise<readonly Tag[]> {
  const own = ++reading;
  const { tags } = await call("library.tags");
  if (own === reading) {
    reported = tags;
    useTags.setState({ loaded: true });
    draw();
  }
  return tags;
}

export const loadTags = async (): Promise<void> => {
  await read();
};

export function followTags(): void {
  on("library.changed", ({ tags }) => {
    // The list on screen stays when it cannot be read again.
    if (tags) loadTags().catch(() => undefined);
  });
  loadTags().catch(() => undefined);
}

/**
 * Shows the change at once, and carries out one after the other. The host gets a whole list, so a
 * change is always applied to what is stored at that moment, and never to what an earlier change
 * was only expected to leave behind.
 */
async function send(
  change: Change,
  carryOut: (tags: readonly Tag[]) => Promise<string | null>,
): Promise<string | null> {
  waiting = [...waiting, change];
  draw();
  const own = last.then(async () => {
    try {
      const result = await carryOut(await read());
      // Until the new list has been read.
      reported = change(reported);
      return result;
    } finally {
      waiting = waiting.filter((each) => each !== change);
      draw();
    }
  });
  last = own.catch(() => undefined);
  try {
    return await own;
  } finally {
    if (waiting.length === 0) await loadTags().catch(() => undefined);
  }
}

/**
 * Adds and changes tags, or their order. Returns what `library.revertTags` undoes, `null` when
 * there was nothing to change.
 */
export const changeTags = (change: Change): Promise<string | null> =>
  send(change, async (stored) => {
    const tags = change(stored);
    if (tags === stored || isSame(tags, stored)) return null;
    return (await call("library.setTags", { tags: [...tags] })).change;
  });

const isSame = (tags: readonly Tag[], others: readonly Tag[]): boolean =>
  tags.length === others.length && tags.every((tag, i) => tag === others[i]);

export const removeTag = (id: string): Promise<string | null> =>
  send(without(id), async (stored) =>
    stored.some((tag) => tag.id === id)
      ? (await call("library.deleteTag", { tag: id })).change
      : null,
  );

const without =
  (id: string): Change =>
  (tags) =>
    tags.filter((tag) => tag.id !== id);

export const mergeTags = (from: string, into: string): Promise<string | null> =>
  send(without(from), async () => (await call("library.mergeTags", { from, into })).change);
