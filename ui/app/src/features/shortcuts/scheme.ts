// The shortcuts that people have chosen: which are in use, which clash, and how they change.
import {
  assignedOf,
  CUSTOM,
  commands,
  findCommand,
  isShortcuts,
  SCHEME,
} from "../../core/commands";
import { type CommandGroup, type CommandSpec, type FixedKeys, features } from "../../core/feature";
import {
  GLOBAL_USUAL,
  isGlobalUsual,
  setGlobalShortcut,
  useGlobalShortcut,
} from "../../core/global-shortcut";
import { closeNotice, notify, showError } from "../../core/notice";
import { setSettings, useSettings } from "../../core/settings";
import { groupOf } from "./items";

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
export const sharing = (shortcut: string, own: CommandSpec | null): readonly CommandSpec[] =>
  commands().filter((other) => {
    if (other.id === own?.id || !assignedOf(other).includes(shortcut)) return false;
    if (!own) return true;
    // Some share one on purpose, and only one of them can run at a time.
    const intended = usualOf(own).includes(shortcut) && usualOf(other).includes(shortcut);
    return !intended && overlap(groupOf(own), groupOf(other));
  });

/** What a feature does itself with the shortcut where `own` works. It cannot be taken away. */
export const fixedTo = (shortcut: string, own: CommandSpec | null): FixedKeys | undefined =>
  own && usualOf(own).includes(shortcut)
    ? undefined
    : features()
        .flatMap(({ keys = [] }) => keys)
        .find(
          ({ group, shortcuts = [], also = [] }) =>
            [...shortcuts, ...also].includes(shortcut) && (!own || overlap(groupOf(own), group)),
        );

const isSame = (a: readonly string[], b: readonly string[]) => a.join("\n") === b.join("\n");

/** What is stored for these shortcuts. */
function settingsFor(custom: Custom) {
  // Only what differs, so that later defaults reach everything else.
  const kept = Object.entries(custom).filter(([id, shortcuts]) => {
    const command = findCommand(id);
    return !command || !isSame(shortcuts, usualOf(command));
  });
  const scheme: Scheme = kept.length > 0 ? "custom" : "default";
  return { [CUSTOM]: Object.fromEntries(kept), [SCHEME]: scheme };
}

interface Change {
  /** Left out when no command changes. */
  settings?: Record<string, unknown> | undefined;
  /** Left out when the search from every application keeps its shortcut. */
  global?: string | null | undefined;
  /** The settings stay when another application has that one. */
  anyway?: boolean;
}

const now = () => {
  const { [CUSTOM]: custom, [SCHEME]: scheme } = useSettings.getState();
  const { shortcut } = useGlobalShortcut.getState();
  return { settings: { [CUSTOM]: custom, [SCHEME]: scheme }, global: shortcut };
};

/**
 * Settings first: they can be taken back when the host does not store the other part, so that
 * both always belong together. A notice says what has failed.
 */
async function store({ settings, global, anyway }: Change): Promise<"stored" | "failed" | "taken"> {
  const before = now().settings;
  if (settings && !(await setSettings(settings))) return "failed";
  if (global === undefined) return "stored";
  const goBack = async () => !settings || setSettings(before, "shortcuts.notRestored");
  try {
    if (await setGlobalShortcut(global)) return "stored";
  } catch (error) {
    if (await goBack()) showError(error, "notice.settingNotSaved");
    return "failed";
  }
  if (!anyway) await goBack();
  return "taken";
}

const REPLACED = "shortcuts-replaced";
let last: Promise<unknown> = Promise.resolve();

/** One after the other, because each change starts from what the one before has left. */
function inTurn<T>(change: () => Promise<T>): Promise<T> {
  const done = last.then(() => {
    // It would undo more than it says.
    closeNotice(REPLACED);
    return change();
  });
  last = done.catch(() => undefined);
  return done;
}

/** `own` gets these shortcuts, and everything else that has them now loses them. */
async function give(own: CommandSpec | null, next: readonly string[]) {
  const before = now();
  const replaces = currentScheme() === "default" && hasCustom();
  const taken = new Set(next.flatMap((each) => sharing(each, own)));
  const changes: [string, readonly string[]][] = [...taken].map((each) => [
    each.id,
    assignedOf(each).filter((shortcut) => !next.includes(shortcut)),
  ]);
  if (own && !isSame(next, assignedOf(own))) changes.push([own.id, next]);
  // What people see counts: changes that are only kept do not come back with a new one.
  const custom = currentScheme() === "custom" ? readCustom() : {};
  const settings =
    changes.length > 0 ? settingsFor({ ...custom, ...Object.fromEntries(changes) }) : undefined;
  const loses = before.global && next.includes(before.global) ? null : undefined;
  const global = own ? loses : (next[0] ?? null);
  const result = await store({ settings, global });
  if (result === "stored" && settings && replaces) {
    offerBack(global === undefined ? { settings: before.settings } : before);
  }
  return result;
}

function offerBack(before: Change): void {
  const undo = async () => {
    if ((await inTurn(() => store(before))) !== "taken") return;
    notify({ kind: "error", text: "settings.shortcuts.conflictInUse" });
  };
  const action = { text: "shortcuts.undo", run: undo };
  notify({ id: REPLACED, kind: "success", text: "shortcuts.replaced", action });
}

/** Gives a command other shortcuts, and takes them away from everything that has them now. */
export const assign = (command: CommandSpec, next: readonly string[]): Promise<unknown> =>
  inTurn(() => give(command, next));

/** The same for the search from every application. False when another application has it. */
export const assignGlobal = async (next: string | null): Promise<boolean> =>
  (await inTurn(() => give(null, next === null ? [] : [next]))) !== "taken";

export const chooseScheme = (scheme: Scheme): Promise<unknown> =>
  inTurn(() => setSettings({ [SCHEME]: scheme }));

export const restoreAll = (): Promise<unknown> =>
  inTurn(async () => {
    const global = isGlobalUsual(useGlobalShortcut.getState()) ? undefined : GLOBAL_USUAL;
    const result = await store({ settings: settingsFor({}), global, anyway: true });
    if (result === "taken") useGlobalShortcut.setState({ refused: true });
  });
