import type { Tag, TagColor, TagUse } from "@goodfiles/contracts";

export const LONGEST_TAG = 32;

/** In the order in which they are offered, with the message that names each. */
export const COLORS: readonly { color: TagColor; label: string }[] = [
  { color: "amber", label: "tags.colorAmber" },
  { color: "green", label: "tags.colorGreen" },
  { color: "rose", label: "tags.colorRed" },
  { color: "blue", label: "tags.colorBlue" },
  { color: "violet", label: "tags.colorViolet" },
  { color: "gray", label: "tags.colorGray" },
];

/** Tags are told apart without the letter case, and without the spaces around them. */
export const tagKey = (name: string): string => name.trim().normalize("NFC").toLowerCase();

export type TagProblem = "empty" | "exists";

export function tagProblem(
  name: string,
  tags: readonly Tag[],
  own: string | null = null,
): TagProblem | null {
  const key = tagKey(name);
  if (key === "") return "empty";
  return tags.some((tag) => tag.id !== own && tagKey(tag.name) === key) ? "exists" : null;
}

/** The color that the fewest tags have, the first one of several. */
export function rarestColor(tags: readonly Tag[]): TagColor {
  const count = (color: TagColor) => tags.filter((tag) => tag.color === color).length;
  return COLORS.reduce<TagColor>(
    (best, { color }) => (count(color) < count(best) ? color : best),
    "amber",
  );
}

/** The list with one tag at another place. */
export function moved(tags: readonly Tag[], id: string, to: number): readonly Tag[] {
  const from = tags.findIndex((tag) => tag.id === id);
  const tag = tags[from];
  const at = Math.min(Math.max(to, 0), tags.length - 1);
  if (!tag || at === from) return tags;
  return tags.toSpliced(from, 1).toSpliced(at, 0, tag);
}

/** What is selected after a tag is gone: the next one, or the one before at the end. */
export function neighbour(tags: readonly Tag[], id: string): string | null {
  const at = tags.findIndex((tag) => tag.id === id);
  return (tags[at + 1] ?? tags[at - 1])?.id ?? null;
}

export const nothingUsed = (tag: string): TagUse => ({
  tag,
  items: 0,
  folders: 0,
  mainFolders: [],
  latest: [],
});
