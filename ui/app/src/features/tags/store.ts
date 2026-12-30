// What the page for tags shows, and what can be done with a tag.
import type { Tag, TagColor, TagUse } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { type Notice, showError, showNotice } from "../../core/notice";
import { mergeTags, setTags, useTags } from "../../core/tags";
import { moved, neighbour, nothingUsed } from "./names";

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
  report(setTags(tagsNow().map((tag) => (tag.id === id ? { ...tag, ...change } : tag))));
}

/** Returns its new place, `null` when it stays where it is. */
export function moveTag(id: string, to: number): number | null {
  const before = tagsNow();
  const tags = moved(before, id, to);
  if (tags === before) return null;
  report(setTags(tags));
  return tags.findIndex((tag) => tag.id === id);
}

/** At the end of the list. Resolves to its identifier. */
export async function addTag(name: string, color: TagColor, sidebar: boolean): Promise<string> {
  const id = crypto.randomUUID();
  await setTags([...tagsNow(), { id, name: name.trim(), color, sidebar }]);
  return id;
}

/** The same, and selects it on the page. */
export async function createTag(name: string, color: TagColor, sidebar: boolean): Promise<void> {
  const added = addTag(name, color, sidebar);
  const id = tagsNow().at(-1)?.id;
  if (id) selectTag(id);
  await added;
}

export const undoable = (change: string | null): Pick<Notice, "action"> =>
  change === null
    ? {}
    : {
        action: {
          label: "tags.undo",
          run: async () => {
            await call("library.revertTags", { change });
          },
        },
      };

/** Without a question, because it can be undone completely. The files stay as they are. */
export async function deleteTag({ id, name }: Tag): Promise<void> {
  const tags = tagsNow();
  if (selectedOf(tags, getState().selected)?.id === id) setState({ selected: neighbour(tags, id) });
  const change = await setTags(tags.filter((tag) => tag.id !== id));
  showNotice({ kind: "success", text: "tags.deleted", values: { name }, ...undoable(change) });
}

export async function mergeInto(from: Tag, into: Tag): Promise<void> {
  setState({ selected: into.id });
  const change = await mergeTags(from.id, into.id);
  const values = { name: from.name, target: into.name };
  showNotice({ kind: "success", text: "tags.merged", values, ...undoable(change) });
}
