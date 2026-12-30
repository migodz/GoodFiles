import type {
  ChecksumAlgorithm,
  DetailField,
  FileDetail,
  ItemFacts,
  Permissions,
  Rights,
} from "@goodfiles/contracts";

/** What can be edited, as it is on the disk or as the reader has changed it. */
export interface Values {
  name: string;
  /** `null` while several items differ. */
  readOnly: boolean | null;
  hidden: boolean | null;
  title: string | null;
  authors: string | null;
  /** 0 to 5, `null` when it cannot be edited. */
  rating: number | null;
}

/** Several authors stand in one field, as Windows shows them. */
const SEPARATOR = "; ";

export function valuesOf(
  name: string,
  facts: Pick<ItemFacts, "readOnly" | "hidden"> | null,
  details: readonly FileDetail[],
): Values {
  const values: Values = {
    name,
    readOnly: facts?.readOnly ?? null,
    hidden: facts?.hidden ?? null,
    title: null,
    authors: null,
    rating: null,
  };
  for (const detail of details) {
    if (detail.field === "title") values.title = detail.value;
    else if (detail.field === "authors") values.authors = detail.value.join(SEPARATOR);
    else if (detail.field === "rating") values.rating = detail.value;
  }
  return values;
}

/** Without the value of the first item where the others have another one. */
export const blankIn =
  (mixed: readonly DetailField[]) =>
  (detail: FileDetail): FileDetail => {
    if (!mixed.includes(detail.field)) return detail;
    if (detail.field === "rating") return { ...detail, value: 0 };
    if (detail.field === "authors" || detail.field === "keywords") return { ...detail, value: [] };
    return { ...detail, value: "" };
  };

/** Only what differs. Spaces around a text do not make it another one. */
export function changesOf(before: Values, now: Values): Partial<Values> {
  const changed = (Object.keys(now) as (keyof Values)[]).filter((key) => {
    const [a, b] = [before[key], now[key]];
    return typeof a === "string" && typeof b === "string" && key !== "name"
      ? a.trim() !== b.trim()
      : a !== b;
  });
  return Object.fromEntries(changed.map((key) => [key, now[key]]));
}

export function detailsOf({ title, authors, rating }: Partial<Values>): FileDetail[] {
  const details: FileDetail[] = [];
  if (title != null) details.push({ field: "title", value: title.trim() });
  if (authors != null) {
    const value = authors.split(/[;；]/).map((each) => each.trim());
    details.push({ field: "authors", value: value.filter(Boolean) });
  }
  if (rating != null) details.push({ field: "rating", value: rating });
  return details;
}

export interface Account {
  name: string;
  full: boolean;
  modify: boolean;
  read: boolean;
}

/** Each level contains the ones after it. */
const LEVELS: Partial<Record<Rights, number>> = {
  fullControl: 3,
  modify: 2,
  readAndExecute: 1,
  listFolderContents: 1,
  read: 1,
};

/**
 * One line for each user or group with what the item itself allows. What is refused counts
 * more than what is allowed, as in Windows.
 */
export function accountsOf({ entries }: Pick<Permissions, "entries">): Account[] {
  const levels = new Map<string, { allowed: number; refused: number }>();
  for (const { name, allow, rights, here } of entries) {
    const level = LEVELS[rights] ?? 0;
    const own = levels.get(name) ?? { allowed: 0, refused: 4 };
    levels.set(name, own);
    if (!here || level === 0) continue;
    if (allow) own.allowed = Math.max(own.allowed, level);
    // Refusing to read leaves nothing, refusing to change leaves reading.
    else own.refused = Math.min(own.refused, level);
  }
  return [...levels].map(([name, { allowed, refused }]) => {
    const level = Math.min(allowed, refused - 1);
    return { name, full: level >= 3, modify: level >= 2, read: level >= 1 };
  });
}

/** What several items have in common: the accounts in all of them, with the least of rights. */
export function shared(items: readonly (readonly Account[])[]): Account[] {
  const [first = [], ...others] = items;
  return first.flatMap((account) => {
    const same = others.map((each) => each.find(({ name }) => name === account.name));
    if (same.includes(undefined)) return [];
    const every = (right: "full" | "modify" | "read") =>
      account[right] && same.every((other) => other?.[right]);
    const { name } = account;
    return [{ name, full: every("full"), modify: every("modify"), read: every("read") }];
  });
}

/** What someone has pasted, without the spaces and signs that programs put around it. */
const clean = (text: string) => text.replace(/[\s:-]/g, "").toLowerCase();

/** Also in a line such as `SHA256: 9f86… *setup.exe`, which programs write for a file. */
function checksumIn(text: string): string {
  const cleaned = clean(text);
  if (LENGTHS[cleaned.length] && /^[0-9a-f]+$/.test(cleaned)) return cleaned;
  const words = text.toLowerCase().match(/(?<![0-9a-z])[0-9a-f]{32,}(?![0-9a-z])/g) ?? [];
  return words.find(({ length }) => LENGTHS[length]) ?? cleaned;
}

/** Digits of each checksum, by which a pasted one is told apart. */
const LENGTHS: Record<number, ChecksumAlgorithm> = {
  32: "md5",
  40: "sha1",
  64: "sha256",
  128: "sha512",
};

/**
 * `null` while there is nothing to compare: no text, or no value of the same algorithm. A text that
 * is no checksum at all cannot match.
 */
export function compare(
  text: string,
  values: Partial<Record<ChecksumAlgorithm, string>>,
): boolean | null {
  const wanted = checksumIn(text);
  if (wanted === "" || Object.keys(values).length === 0) return null;
  const algorithm = LENGTHS[wanted.length];
  if (!algorithm) return false;
  const value = values[algorithm];
  return value === undefined ? null : value === wanted;
}
