// The shortcuts that people have chosen: which are in use, which clash, and how they change.
import { CUSTOM, commands, findCommand, isShortcuts, SCHEME } from "../../core/commands";
import type { CommandGroup, CommandSpec } from "../../core/feature";
import { setSetting, useSettings } from "../../core/settings";
import { commandName, groupOf, type Texts } from "./items";

export type Scheme = "default" | "custom";
type Custom = Readonly<Record<string, readonly string[]>>;

function readCustom(): Custom {
  const stored = useSettings.getState()[CUSTOM];
  if (typeof stored !== "object" || stored === null) return {};
  return Object.fromEntries(
    Object.entries(stored).filter((entry): entry is [string, readonly string[]] =>
      isShortcuts(entry[1]),
    ),
  );
}

export const hasCustom = (): boolean => Object.keys(readCustom()).length > 0;

/** Without changes there is only one scheme, whatever is stored. */
export const currentScheme = (): Scheme =>
  useSettings.getState()[SCHEME] === "custom" && hasCustom() ? "custom" : "default";

const usualOf = (command: CommandSpec): readonly string[] => command.shortcuts ?? [];

/** Every change is one to the own scheme, so its shortcuts count, also while it is not in use. */
const customOf = (command: CommandSpec, custom = readCustom()): readonly string[] =>
  custom[command.id] ?? usualOf(command);

/** They are about the same window and its files. */
const TOGETHER: ReadonlySet<CommandGroup> = new Set([
  "search",
  "files",
  "navigation",
  "windows",
  "view",
  "split",
]);
const overlap = (a: CommandGroup, b: CommandGroup) =>
  a === b || (TOGETHER.has(a) && TOGETHER.has(b));

/**
 * Other commands with the shortcut that work in the same place as `own`. `null` stands for the
 * search from every application, which goes before all of them.
 */
export function sharing(shortcut: string, own: CommandSpec | null): readonly CommandSpec[] {
  const custom = readCustom();
  return commands().filter((other) => {
    if (other.id === own?.id || !customOf(other, custom).includes(shortcut)) return false;
    // Opens the same search.
    if (!own) return other.id !== "search.open";
    // Some share one on purpose, and only one of them can run at a time.
    const intended = usualOf(own).includes(shortcut) && usualOf(other).includes(shortcut);
    return !intended && overlap(groupOf(own), groupOf(other));
  });
}

export const titlesOf = (found: readonly CommandSpec[], text: Texts & { locale: string }): string =>
  new Intl.ListFormat(text.locale).format(found.map((each) => commandName(each, text)));

const isSame = (a: readonly string[], b: readonly string[]) => a.join("\n") === b.join("\n");

async function store(custom: Custom): Promise<void> {
  // Only what differs, so that later defaults reach everything else.
  const kept = Object.entries(custom).filter(([id, shortcuts]) => {
    const command = findCommand(id);
    return !command || !isSame(shortcuts, usualOf(command));
  });
  const scheme: Scheme = kept.length > 0 ? "custom" : "default";
  await Promise.all([
    setSetting(CUSTOM, Object.fromEntries(kept)),
    useSettings.getState()[SCHEME] !== scheme && setSetting(SCHEME, scheme),
  ]);
}

function without(shortcut: string, own: CommandSpec | null, custom: Custom): Custom {
  const changed = sharing(shortcut, own).map((other) => [
    other.id,
    customOf(other, custom).filter((each) => each !== shortcut),
  ]);
  return { ...custom, ...Object.fromEntries(changed) };
}

/** Gives a command other shortcuts, and takes them away from those that have them now. */
export function assign(command: CommandSpec, next: readonly string[]): Promise<void> {
  const free = next.reduce((custom, each) => without(each, command, custom), readCustom());
  return store({ ...free, [command.id]: next });
}

/** Takes a shortcut away from all that would clash with `own`. */
export async function release(shortcut: string, own: CommandSpec | null): Promise<void> {
  if (sharing(shortcut, own).length > 0) await store(without(shortcut, own, readCustom()));
}

export const chooseScheme = (scheme: Scheme): Promise<boolean> => setSetting(SCHEME, scheme);

export const restoreAll = (): Promise<void> => store({});
