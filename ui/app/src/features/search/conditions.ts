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
const isTyped = (day: string): boolean => day >= "1000";

/** The end comes before the start. Then the days are not used. */
export const isReversed = ({ from, to }: Between): boolean =>
  isTyped(from) && isTyped(to) && to < from;

export const hasDays = (between: Between): boolean =>
  (isTyped(between.from) || isTyped(between.to)) && !isReversed(between);

const dayOf = (text: string): Date | null => (isTyped(text) ? new Date(`${text}T00:00`) : null);

function timesOf(modified: Conditions["modified"]): Partial<SearchFilters> {
  if (modified === null) return {};
  if (typeof modified === "string") {
    return { modifiedAfterMs: startOf(now(), 1 - DAYS[modified]) };
  }
  if (!hasDays(modified)) return {};
  const [from, to] = [dayOf(modified.from), dayOf(modified.to)];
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

/** Commands and settings have no type, date or tags, so only files are looked for. */
export const onlyFiles = ({ types, modified, tags }: Conditions): boolean =>
  types.length > 0 ||
  tags.length > 0 ||
  typeof modified === "string" ||
  (modified !== null && hasDays(modified));
