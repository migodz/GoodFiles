// What stands in the way of a new shortcut, in the words of the lists.
import type { CommandSpec } from "../../core/feature";
import { useGlobalShortcut } from "../../core/global-shortcut";
import { commandName, fixedTitle, GLOBAL, readSections, type Texts } from "./items";
import { fixedTo, sharing } from "./scheme";

export interface Conflict {
  /** Those of the new ones that something else has. */
  shortcuts: readonly string[];
  /** Everything that has one of them. */
  names: readonly string[];
}

/** `own` is `null` for the search from every application. */
export function conflictOf(
  next: readonly string[],
  own: CommandSpec | null,
  text: Texts,
): Conflict | null {
  const global = own && useGlobalShortcut.getState().shortcut;
  const names = new Set<string>();
  const shortcuts = next.filter((shortcut) => {
    const found = sharing(shortcut, own).map((command) => commandName(command, text));
    if (shortcut === global) found.push(text.t(`shortcuts.${GLOBAL}`));
    for (const name of found) names.add(name);
    return found.length > 0;
  });
  return names.size > 0 ? { shortcuts, names: [...names] } : null;
}

/** Name of what a feature always does with the shortcut, where `own` works. */
export function fixedName(shortcut: string, own: CommandSpec | null, text: Texts): string | null {
  const keys = fixedTo(shortcut, own);
  return keys ? fixedTitle(keys, text) : null;
}

/** The names that take the most room: of what can lose a shortcut, and of what keeps its own. */
export function longestNames(text: Texts): { other: string; fixed: string } {
  const longest = { other: "", fixed: "" };
  for (const { kind, title } of readSections(text).flatMap(({ items }) => items)) {
    const of = kind === "keys" ? "fixed" : "other";
    if (title.length > longest[of].length) longest[of] = title;
  }
  return longest;
}
