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

/** `taken` is only known when it is tried. */
export type Problem = "invalid" | "system" | "taken";

/**
 * Why a combination cannot be used, or `null`. `everywhere` is for one that works in every
 * application: a function key alone would be lost to all others, and F12 is for debuggers.
 */
export function problemOf(shortcut: string, { everywhere = false } = {}): Problem | null {
  const keys = shortcut.split(/\+(?!$)/);
  const last = keys.at(-1) ?? "";
  // A window menu is opened rarely, and people like this one for a search.
  const free = everywhere && shortcut === "Alt+Space";
  if (keys.includes("Win") || (RESERVED.has(shortcut) && !free)) return "system";
  const isFunction = FUNCTION.test(last);
  const known = [...last].length === 1 || isFunction || NAMED.test(last) || ARROWS.test(last);
  if (!known) return "invalid";
  if (everywhere && last === "F12") return "system";
  if (keys.includes("Ctrl") || keys.includes("Alt")) return null;
  return isFunction && (!everywhere || keys.includes("Shift")) ? null : "invalid";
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
