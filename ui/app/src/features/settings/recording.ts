// Which combinations can be recorded as a shortcut.
import { shortcutOf } from "../../core/commands";

const MODIFIERS = ["Control", "Alt", "Shift", "Meta", "AltGraph"];

/** Windows acts on these before any application, or people rely on them everywhere. */
const RESERVED = new Set([
  "Alt+Tab",
  "Alt+Shift+Tab",
  "Ctrl+Alt+Tab",
  "Alt+Esc",
  "Alt+Shift+Esc",
  "Ctrl+Esc",
  "Ctrl+Shift+Esc",
  "Ctrl+Alt+Delete",
  "Alt+Space",
  "Alt+F4",
]);

export type Problem = "invalid" | "system";

/** Why a combination cannot be used, or `null`. */
export function problemOf(shortcut: string): Problem | null {
  const keys = shortcut.split(/\+(?!$)/);
  if (keys.includes("Win") || RESERVED.has(shortcut)) return "system";
  const last = keys.at(-1) ?? "";
  const allowed = keys.includes("Ctrl") || keys.includes("Alt") || /^F\d{1,2}$/.test(last);
  return allowed ? null : "invalid";
}

/** What is held: a whole combination, or only the first keys of one, for example `Ctrl+Alt`. */
export function pressedOf(event: KeyboardEvent): { shortcut: string; complete: boolean } {
  if (!MODIFIERS.includes(event.key)) return { shortcut: shortcutOf(event), complete: true };
  const held = [
    event.ctrlKey && "Ctrl",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Win",
  ].filter((name) => typeof name === "string");
  return { shortcut: held.join("+"), complete: false };
}
