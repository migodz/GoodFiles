// The items of the tag on screen, and what is selected among them.
import type { ItemRecord } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../../core/bridge";
import { activeTab, navigate, placeOf } from "../../../core/navigation";
import { showError, showNotice } from "../../../core/notice";
import { useTags } from "../../../core/tags";
import { selectWhenListed } from "../../operations/perform";
import { assign } from "../assigned";
import {
  DEFAULT_VIEW,
  type Group,
  groupsOf,
  itemOf,
  type TagItem,
  type TagView,
  viewOf,
} from "./layout";

interface Shown {
  tag: string | null;
  /** False until there is something to show. */
  loaded: boolean;
  error: HostError | null;
  view: TagView;
  groups: readonly Group[];
  /** In the order on screen. */
  items: readonly TagItem[];
  /** Paths. */
  selection: ReadonlySet<string>;
  /** Where the keyboard is, and where a range begins. */
  current: number;
  anchor: number;
}

const NOTHING: Shown = {
  tag: null,
  loaded: false,
  error: null,
  view: DEFAULT_VIEW,
  groups: [],
  items: [],
  selection: new Set(),
  current: 0,
  anchor: 0,
};

export const useTagItems = create<Shown>(() => NOTHING);
const { getState, setState } = useTagItems;

/** Selection and keyboard stay with the same items. */
function show(items: readonly TagItem[], view: TagView): void {
  const before = getState();
  const groups = groupsOf(items, view);
  const all = groups.flatMap((group) => group.items);
  const paths = new Map(all.map(({ path }, i) => [path, i]));
  const placed = (index: number) => {
    const path = before.items[index]?.path;
    const at = path === undefined ? undefined : paths.get(path);
    return at ?? Math.max(0, Math.min(index, all.length - 1));
  };
  setState({
    view,
    groups,
    items: all,
    selection: new Set([...before.selection].filter((path) => paths.has(path))),
    current: placed(before.current),
    anchor: placed(before.anchor),
  });
}

/** Items that are being removed. The host may still report them. */
const leaving = new Set<string>();
let reading = 0;

async function load(tag: string): Promise<void> {
  const own = ++reading;
  const { items, view } = await call("library.tagged", { tag });
  const details = items.length > 0 ? await detailsOf(items) : [];
  if (own !== reading || getState().tag !== tag) return;
  const { loaded, view: shown } = getState();
  show(
    details.filter(({ path }) => !leaving.has(path)),
    loaded ? shown : viewOf(view),
  );
  setState({ loaded: true, error: null });
}

async function detailsOf(items: readonly ItemRecord[]): Promise<TagItem[]> {
  const { items: details } = await call("browse.itemDetails", {
    paths: items.map(({ path }) => path),
  });
  // What cannot be read does not tell what it is.
  const folders = new Set(items.filter(({ folder }) => folder).map(({ path }) => path));
  return details.map((each) => itemOf(folders.has(each.path) ? { ...each, kind: "folder" } : each));
}

/** While the page is open. */
export function followItems(tag: string): () => void {
  if (getState().tag !== tag) setState({ ...NOTHING, tag });
  const read = () =>
    load(tag).catch((error: unknown) => {
      if (getState().tag !== tag || getState().loaded) return;
      setState({ error: error instanceof HostError ? error : new HostError({ code: "internal" }) });
    });
  void read();
  const stops = [
    on("library.changed", ({ tags, paths, more }) => {
      if (tags || more || paths.length > 0) void read();
    }),
    on("ops.itemsChanged", () => void read()),
  ];
  return () => {
    for (const stop of stops) stop();
  };
}

export const reload = (): void => {
  const { tag } = getState();
  if (tag) load(tag).catch(showError);
};

export function changeView(change: Partial<TagView>): void {
  const { tag, view: before, items } = getState();
  if (!tag) return;
  const view = { ...before, ...change };
  show(items, view);
  call("library.setTagView", { tag, view }).catch(showError);
}

/** `add` is a range as well, and keeps what is selected already. */
export type SelectHow = "only" | "toggle" | "range" | "add" | "none";

/** `none` only moves the keyboard. */
export function select(index: number, how: SelectHow): void {
  const { items, selection, anchor } = getState();
  if (items.length === 0) return;
  const current = Math.max(0, Math.min(index, items.length - 1));
  const path = items[current]?.path ?? "";
  if (how === "none") setState({ current });
  else if (how === "only") setState({ current, anchor: current, selection: new Set([path]) });
  else if (how === "range" || how === "add") {
    const [from, to] = anchor < current ? [anchor, current] : [current, anchor];
    const range = items.slice(from, to + 1).map((item) => item.path);
    setState({ current, selection: new Set(how === "add" ? [...selection, ...range] : range) });
  } else {
    const next = new Set(selection);
    if (!next.delete(path)) next.add(path);
    setState({ current, anchor: current, selection: next });
  }
}

export const selectAll = (): void =>
  setState(({ items }) => ({ selection: new Set(items.map(({ path }) => path)) }));
export const clearSelection = (): void => setState({ selection: new Set() });

const isOpen = (): boolean => placeOf(activeTab()).kind === "tag";
export const countSelected = (): number => (isOpen() ? getState().selection.size : 0);
/** In the order on screen. */
export const selectedItems = (): TagItem[] => {
  const { items, selection } = getState();
  return isOpen() ? items.filter(({ path }) => selection.has(path)) : [];
};

export async function openSelected(): Promise<void> {
  const items = selectedItems();
  const [first] = items;
  if (!first) return;
  if (items.some(({ state }) => state === "offline")) {
    return showNotice({ kind: "error", text: "error.networkUnreachable" });
  }
  const files = items.filter(({ kind }) => kind !== "folder");
  if (files.length > 0) {
    const refs = files.map(({ path }) => ({ kind: "path" as const, path }));
    await call("shell.open", { items: refs, app: null });
  }
  if (items.length === 1 && first.kind === "folder") {
    return navigate.to({ kind: "folder", path: first.path });
  }
  for (const { kind, path } of items) {
    if (kind === "folder") navigate.openTab({ kind: "folder", path });
  }
}

export function openLocation(): void {
  const [first] = selectedItems();
  if (!first) return;
  navigate.to({ kind: "folder", path: first.folder });
  const here = selectedPathsIn(first.folder);
  selectWhenListed(here.length > 0 ? here : [first.path]);
}

const selectedPathsIn = (folder: string): string[] => {
  const { items, selection } = getState();
  return items
    .filter((item) => item.folder === folder && selection.has(item.path))
    .map(({ path }) => path);
};

export async function copyPaths(): Promise<void> {
  const text = selectedItems()
    .map(({ path }) => path)
    .join("\r\n");
  if (!text) return;
  await call("shell.setClipboardText", { text });
  showNotice({ kind: "info", text: "operations.pathCopied" });
}

export async function copyFiles(): Promise<void> {
  const items = selectedItems().map(({ path }) => ({ kind: "path" as const, path }));
  if (items.length > 0) await call("shell.setClipboard", { items, effect: "copy" });
}

/** They leave at once, and come back when that fails or is undone. */
export async function removeTag(): Promise<void> {
  const { tag: id, items, view } = getState();
  const tag = useTags.getState().tags.find((each) => each.id === id);
  const removed = selectedItems();
  const paths = removed.map(({ path }) => path);
  if (!tag || paths.length === 0) return;
  for (const path of paths) leaving.add(path);
  show(
    items.filter(({ path }) => !leaving.has(path)),
    view,
  );
  try {
    await assign(paths, tag, false);
    for (const path of paths) leaving.delete(path);
  } catch (error) {
    for (const path of paths) leaving.delete(path);
    if (getState().tag === id) {
      const { items: rest, view: now, selection } = getState();
      const missing = removed.filter(({ path }) => !rest.some((item) => item.path === path));
      show([...rest, ...missing], now);
      if (selection.size === 0) setState({ selection: new Set(paths) });
    }
    throw error;
  }
}
