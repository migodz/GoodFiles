// How the list is divided: by the day of the last use, and by what the filter leaves.
import type { FileKind, RecentItem } from "@goodfiles/contracts";
import { dayNumber } from "../home/dates";
import { pathKey } from "../home/paths";
import { startOf } from "./periods";

const GROUPS = [
  "future",
  "today",
  "yesterday",
  "earlierThisWeek",
  "lastWeek",
  "earlierThisMonth",
  "lastMonth",
  "earlierThisYear",
  "earlier",
] as const;
export type GroupId = (typeof GROUPS)[number];

/** Weeks begin on Monday. */
export function groupOf(date: Date, today: Date): GroupId {
  const age = dayNumber(today) - dayNumber(date);
  if (age < 0) return "future";
  if (age === 0) return "today";
  if (age === 1) return "yesterday";
  const weekday = (today.getDay() + 6) % 7;
  if (age <= weekday) return "earlierThisWeek";
  if (age <= weekday + 7) return "lastWeek";
  const monthOf = (d: Date) => d.getFullYear() * 12 + d.getMonth();
  const months = monthOf(today) - monthOf(date);
  if (months === 0) return "earlierThisMonth";
  if (months === 1) return "lastMonth";
  return date.getFullYear() === today.getFullYear() ? "earlierThisYear" : "earlier";
}

export const TYPES = [
  "folders",
  "documents",
  "images",
  "media",
  "archives",
  "code",
  "other",
] as const;
export type TypeId = (typeof TYPES)[number];

const TYPE_OF: Partial<Record<FileKind, TypeId>> = {
  folder: "folders",
  document: "documents",
  spreadsheet: "documents",
  presentation: "documents",
  pdf: "documents",
  text: "documents",
  image: "images",
  audio: "media",
  video: "media",
  archive: "archives",
  code: "code",
};
const typeOf = ({ folder, kind }: RecentItem): TypeId =>
  folder ? "folders" : (TYPE_OF[kind] ?? "other");

export const PERIODS = ["today", "last7Days", "last30Days"] as const;
export type PeriodId = (typeof PERIODS)[number];

export interface Filter {
  /** Any of these. None means all. */
  types: ReadonlySet<TypeId>;
  period: PeriodId | null;
}
export const isFiltering = ({ types, period }: Filter): boolean =>
  types.size > 0 || period !== null;

/** When the chosen period began. */
const beginOf = (period: PeriodId | null, now: Date) =>
  period === null ? 0 : startOf(period, now);

/** How many of each type there are, whatever types are chosen. */
export function countTypes(
  items: readonly RecentItem[],
  period: PeriodId | null,
  today: Date,
): ReadonlyMap<TypeId, number> {
  const begin = beginOf(period, today);
  const counts = new Map<TypeId, number>();
  for (const item of items) {
    if (item.openedMs < begin) continue;
    const type = typeOf(item);
    counts.set(type, (counts.get(type) ?? 0) + 1);
  }
  return counts;
}

export interface Line {
  key: string;
  /** `null` for the heading of a group. */
  item: RecentItem | null;
  group: GroupId | null;
}

export interface Group {
  id: GroupId;
  open: boolean;
  items: readonly RecentItem[];
}

export interface Arrangement {
  folders: readonly RecentItem[];
  groups: readonly Group[];
  /** Everything the arrow keys go through, from top to bottom. */
  lines: readonly Line[];
  /** Position in `lines` by key. */
  at: ReadonlyMap<string, number>;
  /** Files that the filter leaves, also in closed groups. */
  files: number;
}

export const keyOf = ({ path }: RecentItem): string => `item:${pathKey(path)}`;
export const groupKey = (id: GroupId): string => `group:${id}`;

export function arrange(
  all: { files: readonly RecentItem[]; folders: readonly RecentItem[] },
  { types, period }: Filter,
  closed: ReadonlySet<GroupId>,
  today: Date,
): Arrangement {
  const begin = beginOf(period, today);
  const passes = (item: RecentItem) =>
    (types.size === 0 || types.has(typeOf(item))) && item.openedMs >= begin;
  const folders = all.folders.filter(passes);
  const files = all.files.filter(passes);
  const byGroup = Map.groupBy(files, ({ openedMs }) => groupOf(new Date(openedMs), today));
  const groups = GROUPS.flatMap((id) => {
    const items = byGroup.get(id);
    return items ? [{ id, items, open: !closed.has(id) }] : [];
  });
  const lines: Line[] = folders.map((item) => ({ key: keyOf(item), item, group: null }));
  for (const { id, items, open } of groups) {
    lines.push({ key: groupKey(id), item: null, group: id });
    if (open) for (const item of items) lines.push({ key: keyOf(item), item, group: id });
  }
  return {
    folders,
    groups,
    lines,
    at: new Map(lines.map(({ key }, index) => [key, index])),
    files: files.length,
  };
}

/** With or without one member. */
export function toggled<T>(set: ReadonlySet<T>, member: T): ReadonlySet<T> {
  const next = new Set(set);
  if (!next.delete(member)) next.add(member);
  return next;
}
