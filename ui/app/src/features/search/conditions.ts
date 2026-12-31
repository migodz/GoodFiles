// What narrows a search besides its text. The command bar and the results share it.
import type { FileKind, SearchFilters } from "@goodfiles/contracts";
import { now } from "../../core/params";
import { noFilters } from "./session";

/** What belongs to each type, in the order of the menu. */
const KINDS = {
  folders: ["folder"],
  documents: ["document", "spreadsheet", "presentation", "pdf", "text"],
  images: ["image"],
  media: ["audio", "video"],
  archives: ["archive"],
  code: ["code"],
  other: ["font", "design", "application", "shortcut", "other"],
} satisfies Record<string, readonly FileKind[]>;

export type TypeId = keyof typeof KINDS;
export const TYPES = Object.keys(KINDS) as readonly TypeId[];

/** Days that end today, by how many there are. */
const DAYS = { today: 1, last7Days: 7, last30Days: 30 };

export type Period = keyof typeof DAYS;
export const PERIODS = Object.keys(DAYS) as readonly Period[];

/** Both days are included, as `2026-12-30`; empty is open on that side. */
export interface Between {
  from: string;
  to: string;
}

export interface Conditions {
  /** The folder that is searched with everything below it; `null` for all locations. */
  within: string | null;
  types: readonly TypeId[];
  modified: Period | Between | null;
  /** Ids. An item with one of them is enough. */
  tags: readonly string[];
}

export const noConditions: Conditions = { within: null, types: [], modified: null, tags: [] };

/** The start of a day, `later` days after it. Not every day has 24 hours. */
const startOf = (day: Date, later = 0): number =>
  new Date(day.getFullYear(), day.getMonth(), day.getDate() + later).getTime();

/** While `2026` is being typed, the field goes through the years 2, 20 and 202. */
const dayOf = (text: string): Date | null =>
  /^[1-9]\d{3}-\d\d-\d\d$/.test(text) ? new Date(`${text}T00:00`) : null;

/** The end comes before the start. Then the days are not used. */
export const isReversed = ({ from, to }: Between): boolean =>
  dayOf(from) !== null && dayOf(to) !== null && to < from;

/** The days that are used, `null` for a side that is open. */
export function daysOf(modified: Conditions["modified"]): { from: Date | null; to: Date | null } {
  if (modified === null || typeof modified === "string" || isReversed(modified)) {
    return { from: null, to: null };
  }
  return { from: dayOf(modified.from), to: dayOf(modified.to) };
}

function timesOf(modified: Conditions["modified"]): Partial<SearchFilters> {
  if (typeof modified === "string") {
    return { modifiedAfterMs: startOf(now(), 1 - DAYS[modified]) };
  }
  const { from, to } = daysOf(modified);
  return {
    modifiedAfterMs: from && startOf(from),
    // The last moment of that day.
    modifiedBeforeMs: to && startOf(to, 1) - 1,
  };
}

/** Days count from today, so this is asked for with every search. */
export const filtersOf = ({ within, types, modified, tags }: Conditions): SearchFilters => ({
  ...noFilters,
  ...timesOf(modified),
  within,
  kinds: types.flatMap((type) => KINDS[type]),
  tags: [...tags],
});

/** Whether this one narrows the search now. */
export function isSet(conditions: Conditions, id: keyof Conditions): boolean {
  const { within, modified } = conditions;
  if (id === "within") return within !== null;
  if (id !== "modified") return conditions[id].length > 0;
  const { from, to } = daysOf(modified);
  return typeof modified === "string" || from !== null || to !== null;
}

/** Commands and settings have no type, date or tags, so only files are looked for. */
export const onlyFiles = (conditions: Conditions): boolean =>
  isSet(conditions, "types") || isSet(conditions, "modified") || isSet(conditions, "tags");
