// Which combinations can be recorded as a shortcut.
import { shortcutOf } from "../../core/commands";

const MODIFIERS = ["Control", "Alt", "Shift", "Meta", "AltGraph"];

/** Windows acts on these before any application, or people rely on them everywhere. */
const RESERVED = new Set([
  "Alt+Tab",
  "Alt+Shift+Tab",
  "Ctrl+Alt+Tab",
  "Ctrl+Alt+Shift+Tab",
  "Alt+Esc",
  "Alt+Shift+Esc",
  "Ctrl+Esc",
  "Ctrl+Shift+Esc",
  "Ctrl+Alt+Delete",
  "Alt+Space",
  "Alt+F4",
]);

/** Keys that the host knows by name. Others, such as Caps Lock, do something of their own. */
const NAMED = /^(Space|Enter|Tab|Esc|Backspace|Insert|Delete|Home|End|Page(Up|Down)|Pause)$/;
const ARROWS = /^(Up|Down|Left|Right)$/;
const FUNCTION = /^F([1-9]|1\d|2[0-4])$/;

/** Commands that people use all the time, in nearly every application. */
const COMMON = /^Ctrl\+[ACFNOPSTVWXYZ]$/;

/**
 * `key` is for one that no shortcut can have, and `fixed` for one that a page needs itself.
 * `taken` is only known when it is tried.
 */
export type Problem = "key" | "invalid" | "system" | "common" | "taken" | "fixed";

const partsOf = (shortcut: string) => shortcut.split(/\+(?!$)/);

/** Whether the pressed key can be in a shortcut at all. */
export function isUsable(event: KeyboardEvent, everywhere: boolean): boolean {
  const key = partsOf(shortcutOf(event)).at(-1) ?? "";
  // Windows tells the numbers beside the letters from those in the block at the side.
  if (everywhere && event.code.startsWith("Numpad") && event.code !== "NumpadEnter") return false;
  if ([...key].length === 1) return !everywhere || /^[!-~]$/.test(key);
  return FUNCTION.test(key) || NAMED.test(key) || ARROWS.test(key);
}

/**
 * Why a combination cannot be used, or `null`. `everywhere` is for one that works in every
 * application and is lost to all others. F12 is for debuggers.
 */
export function problemOf(shortcut: string, { everywhere = false } = {}): Problem | null {
  const keys = partsOf(shortcut);
  const last = keys.at(-1) ?? "";
  // A window menu is opened rarely, and people like this one for a search.
  const free = everywhere && shortcut === "Alt+Space";
  if (keys.includes("Win") || (RESERVED.has(shortcut) && !free)) return "system";
  if (everywhere && last === "F12") return "system";
  if (everywhere && COMMON.test(shortcut)) return "common";
  const allowed = keys.includes("Ctrl") || keys.includes("Alt");
  return allowed || (!everywhere && FUNCTION.test(last)) ? null : "invalid";
}

/** The keys that only change others, in the order in which they are shown. */
export const heldOf = (
  event: Pick<KeyboardEvent, "ctrlKey" | "altKey" | "shiftKey" | "metaKey">,
): string =>
  [
    event.ctrlKey && "Ctrl",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Win",
  ]
    .filter((name) => typeof name === "string")
    .join("+");

/** What is held: a whole combination, or only the first keys of one, for example `Ctrl+Alt`. */
export const pressedOf = (event: KeyboardEvent): { shortcut: string; complete: boolean } =>
  MODIFIERS.includes(event.key)
    ? { shortcut: heldOf(event), complete: false }
    : { shortcut: shortcutOf(event), complete: true };

let recorders = 0;

/** Counts a field that waits for keys, until the returned function is called. */
export function startRecording(): () => void {
  recorders += 1;
  return () => {
    recorders -= 1;
  };
}

/** While this is so, no command may run, whatever it was pressed with. */
export const isRecording = (): boolean => recorders > 0;
