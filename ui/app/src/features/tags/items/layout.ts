// Where the items of a tag are drawn, without anything of the page.
import type { ItemDetails } from "@goodfiles/contracts";
import { parentPath } from "../../operations/paths";

export type Sort = "name" | "modified" | "size";

/** Remembered for each tag. */
export interface TagView {
  mode: "gallery" | "list";
  sort: Sort;
  descending: boolean;
  byFolder: boolean;
  /** 0 to 4. */
  size: number;
}

export const DEFAULT_VIEW: TagView = {
  mode: "gallery",
  sort: "modified",
  descending: true,
  byFolder: true,
  size: 2,
};

/** What was remembered can be of another version. */
export function viewOf(kept: unknown): TagView {
  const { mode, sort, descending, byFolder, size } = Object(kept) as Partial<TagView>;
  const known = <T>(value: T | undefined, all: readonly T[], otherwise: T): T =>
    value !== undefined && all.includes(value) ? value : otherwise;
  return {
    mode: known(mode, ["gallery", "list"], DEFAULT_VIEW.mode),
    sort: known(sort, ["name", "modified", "size"], DEFAULT_VIEW.sort),
    descending: known(descending, [true, false], DEFAULT_VIEW.descending),
    byFolder: known(byFolder, [true, false], DEFAULT_VIEW.byFolder),
    size: known(size, [0, 1, 2, 3, 4], DEFAULT_VIEW.size),
  };
}

export interface TagItem extends ItemDetails {
  name: string;
  folder: string;
}

export const itemOf = (details: ItemDetails): TagItem => ({
  ...details,
  name: details.path.slice(details.path.lastIndexOf("\\") + 1),
  folder: parentPath(details.path),
});

export interface Group {
  folder: string;
  items: readonly TagItem[];
}

const { compare } = new Intl.Collator("zh-CN", { numeric: true });

const ORDER: Record<Sort, (a: TagItem, b: TagItem) => number> = {
  name: (a, b) => compare(a.name, b.name),
  modified: (a, b) => (a.modifiedMs ?? 0) - (b.modifiedMs ?? 0),
  size: (a, b) => (a.size ?? 0) - (b.size ?? 0),
};

/** The folder with the latest change first. Without groups, all are in one. */
export function groupsOf(items: readonly TagItem[], view: TagView): Group[] {
  const by = ORDER[view.sort];
  const sorted = items.toSorted(
    (a, b) => (view.descending ? by(b, a) : by(a, b)) || ORDER.name(a, b),
  );
  if (!view.byFolder) return sorted.length > 0 ? [{ folder: "", items: sorted }] : [];
  const latest = (group: Group) =>
    group.items.reduce((most, { modifiedMs }) => Math.max(most, modifiedMs ?? 0), 0);
  // Windows ignores the letter case.
  const folders = Map.groupBy(sorted, ({ folder }) => folder.toLowerCase());
  return [...folders.values()]
    .map((own) => ({ folder: own[0]?.folder ?? "", items: own }))
    .map((group) => ({ group, ms: latest(group) }))
    .sort((a, b) => b.ms - a.ms || compare(a.group.folder, b.group.folder))
    .map(({ group }) => group);
}

/** Items side by side, below the folders that they are in. */
export interface Line {
  top: number;
  height: number;
  /** Whether there are headings above the items. */
  heads: readonly { group: Group; column: number; span: number }[];
  /** Numbers of the items, in the order of all groups. */
  items: readonly { index: number; column: number }[];
}

export interface Metrics {
  columns: number;
  /** Of an item, without the space around it. */
  item: number;
  /** Of a heading with the space below it. */
  head: number;
  /** Between lines of one group, and before the next group. */
  gap: number;
  groupGap: number;
}

/** Small groups share a line and are never split; a group with more has lines of its own. */
export function linesOf(groups: readonly Group[], metrics: Metrics): Line[] {
  const { columns, item, head, gap, groupGap } = metrics;
  const lines: Line[] = [];
  let next = 0;
  let free = 0;
  let open: { heads: Line["heads"][number][]; items: Line["items"][number][] } | null = null;
  const add = (headed: boolean, sameGroup: boolean) => {
    const before = lines.at(-1);
    const top = before ? before.top + before.height + (sameGroup ? gap : groupGap) : 0;
    open = { heads: [], items: [] };
    lines.push({ top, height: item + (headed ? head : 0), ...open });
    free = columns;
    return open;
  };
  for (const group of groups) {
    const count = group.items.length;
    const headed = group.folder !== "";
    let line = open && count <= free ? open : add(headed, false);
    let column = columns - free;
    if (headed) line.heads.push({ group, column, span: Math.min(count, columns) });
    for (let i = 0; i < count; i++) {
      if (column === columns) {
        line = add(false, true);
        column = 0;
      }
      line.items.push({ index: next++, column: column++ });
    }
    // What is left beside the last line of a large group stays empty.
    free = count > columns ? 0 : columns - column;
  }
  return lines;
}

export const heightOf = (lines: readonly Line[]): number => {
  const last = lines.at(-1);
  return last ? last.top + last.height : 0;
};

/** The first line that ends below this position. */
export function lineAt(lines: readonly Line[], position: number): number {
  let [from, to] = [0, lines.length];
  while (from < to) {
    const middle = (from + to) >> 1;
    const { top, height } = lines[middle] as Line;
    if (top + height <= position) from = middle + 1;
    else to = middle;
  }
  return from;
}

export const lineOf = (lines: readonly Line[], index: number): number =>
  lines.findIndex(({ items }) => (items.at(-1)?.index ?? -1) >= index);

/** The item so many lines further, in the same column or the nearest one. */
export function below(lines: readonly Line[], index: number, by: number): number {
  const at = lineOf(lines, index);
  const column = lines[at]?.items.find((item) => item.index === index)?.column ?? 0;
  const line = lines[at + by];
  if (!line) return index;
  const own = line.items.findLast((item) => item.column <= column) ?? line.items[0];
  return own?.index ?? index;
}

const GAP = 18;
const NARROWEST = [120, 150, 180, 240, 320];
/** Of the ground behind a picture. It does not depend on the width of the window. */
const HEIGHTS = [92, 115, 138, 184, 245];
const NAME = 29;

export interface Tiles extends Metrics {
  width: number;
  ground: number;
}

/** `room` is the width of the page, `low` a window with little height. */
export function tilesFor(room: number, size: number, low: boolean): Tiles {
  const columns = Math.max(1, Math.floor((room + GAP) / ((NARROWEST[size] ?? 180) + GAP)));
  const ground = Math.round((HEIGHTS[size] ?? 138) * (low ? 112 / 138 : 1));
  return {
    columns,
    width: (room - GAP * (columns - 1)) / columns,
    ground,
    item: ground + NAME,
    head: 36,
    gap: low ? 16 : 20,
    groupGap: low ? 16 : 26,
  };
}

export const leftOf = (column: number, width: number): number => column * (width + GAP);
/** Of something that is as wide as several items. */
export const widthOf = (span: number, width: number): number => leftOf(span, width) - GAP;
