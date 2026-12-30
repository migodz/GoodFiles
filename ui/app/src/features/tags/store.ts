// What the page for tags shows, and what can be done with a tag.
import type { Tag, TagColor, TagUse } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { type Notice, showError, showNotice } from "../../core/notice";
import { changeTags, mergeTags, removeTag, useTags } from "../../core/tags";
import { moved, neighbour, nothingUsed, tagKey } from "./names";

interface Page {
  /** By tag. */
  uses: ReadonlyMap<string, TagUse>;
  /** Chosen on the page; what is gone counts as the first one. */
  selected: string | null;
  /** The panel for changing the selected one. */
  panel: boolean;
}

export const useTagPage = create<Page>(() => ({ uses: new Map(), selected: null, panel: true }));

const { getState, setState } = useTagPage;
const tagsNow = () => useTags.getState().tags;

export const selectedOf = (tags: readonly Tag[], selected: string | null): Tag | undefined =>
  tags.find(({ id }) => id === selected) ?? tags[0];

export const useSelectedTag = (): Tag | undefined => {
  const tags = useTags((state) => state.tags);
  return selectedOf(
    tags,
    useTagPage((state) => state.selected),
  );
};

/** One object for each tag that nothing has, so that it does not look changed. */
const unused = new Map<string, TagUse>();
const unusedOf = (tag: string): TagUse => {
  const use = unused.get(tag) ?? nothingUsed(tag);
  unused.set(tag, use);
  return use;
};

export const useOf = (tag: string): TagUse =>
  useTagPage(({ uses }) => uses.get(tag) ?? unusedOf(tag));

/** Also opens the panel again. */
export const selectTag = (selected: string): void => setState({ selected, panel: true });
export const keepSelected = (id: string | undefined): void => {
  if (id !== undefined) setState({ selected: id });
};
export const showPanel = (panel: boolean): void => setState({ panel });

async function loadUses(): Promise<void> {
  const { tags } = await call("library.tagUses");
  setState({ uses: new Map(tags.map((use) => [use.tag, use])) });
}

/** Counts anew while the page is open. */
export function followUses(): () => void {
  loadUses().catch(showError);
  return on("library.changed", ({ tags, paths, more }) => {
    if (tags || more || paths.length > 0) loadUses().catch(() => undefined);
  });
}

const report = (promise: Promise<unknown>): void => {
  promise.catch(showError);
};

export function changeTag(id: string, change: Partial<Omit<Tag, "id">>): void {
  const { name } = change;
  const isNamed = (tag: Tag) =>
    name !== undefined && tag.id !== id && tagKey(tag.name) === tagKey(name);
  const apply = (tags: readonly Tag[]) =>
    // Another window can have used the name a moment ago.
    tags.some(isNamed) ? tags : tags.map((tag) => (tag.id === id ? { ...tag, ...change } : tag));
  report(
    changeTags(apply).then(() => {
      if (name === undefined || !tagsNow().some(isNamed)) return;
      showNotice({ kind: "error", text: "tags.nameExists", values: { name } });
    }),
  );
}

/** Returns its new place, `null` when it stays where it is. */
export function moveTag(id: string, to: number): number | null {
  const before = tagsNow();
  const tags = moved(before, id, to);
  if (tags === before) return null;
  report(changeTags((all) => moved(all, id, to)));
  return tags.findIndex((tag) => tag.id === id);
}

/** At the end of the list. Resolves to its identifier, or to that of one with the same name. */
export async function addTag(
  name: string,
  color: TagColor,
  sidebar: boolean,
  id: string = crypto.randomUUID(),
): Promise<string> {
  const same = (tags: readonly Tag[]) => tags.find((tag) => tagKey(tag.name) === tagKey(name));
  await changeTags((tags) =>
    same(tags) ? tags : [...tags, { id, name: name.trim(), color, sidebar }],
  );
  return same(tagsNow())?.id ?? id;
}

/** The same, and selects it on the page. */
export async function createTag(name: string, color: TagColor, sidebar: boolean): Promise<void> {
  const id = crypto.randomUUID();
  const added = addTag(name, color, sidebar, id);
  selectTag(id);
  selectTag(await added);
}

export const undoable = (change: string | null, onUndone?: () => void): Pick<Notice, "action"> =>
  change === null
    ? {}
    : {
        action: {
          label: "tags.undo",
          run: async () => {
            await call("library.revertTags", { change });
            onUndone?.();
          },
        },
      };

/** Without a question, because it can be undone completely. The files stay as they are. */
export async function deleteTag({ id, name }: Tag): Promise<void> {
  const tags = tagsNow();
  if (selectedOf(tags, getState().selected)?.id === id) setState({ selected: neighbour(tags, id) });
  const change = await removeTag(id);
  showNotice({ kind: "success", text: "tags.deleted", values: { name }, ...undoable(change) });
}

/** For the pages of those that were merged. */
const merged = new Map<string, string>();

/** The tag that has the items of a merged one, `null` when it was not merged. */
export function mergedInto(id: string): string | null {
  const exists = (tag: string) => tagsNow().some((each) => each.id === tag);
  // Merging back after an undo can lead round in a circle.
  const passed = new Set<string>([id]);
  let target = merged.get(id);
  while (target !== undefined && !exists(target)) {
    if (passed.has(target)) return null;
    passed.add(target);
    target = merged.get(target);
  }
  return target ?? null;
}

export async function mergeInto(from: Tag, into: Tag): Promise<void> {
  setState({ selected: into.id });
  merged.set(from.id, into.id);
  merged.delete(into.id);
  const change = await mergeTags(from.id, into.id).catch((error: unknown) => {
    merged.delete(from.id);
    throw error;
  });
  const values = { name: from.name, target: into.name };
  const undo = undoable(change, () => merged.delete(from.id));
  showNotice({ kind: "success", text: "tags.merged", values, ...undo });
}
