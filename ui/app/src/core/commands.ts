// Every action has one entry here: shortcuts, menus and the command bar all start from it.
import { type CommandSpec, features } from "./feature";
import { useSettings } from "./settings";

export const commands = (): readonly CommandSpec[] => features().flatMap((f) => f.commands ?? []);

/** Changed shortcuts by command, `{ "folder.refresh": ["F6"] }`. */
const CUSTOM = "shortcuts.custom";

export function shortcutsOf(command: CommandSpec): readonly string[] {
  const custom = useSettings.getState()[CUSTOM] as Record<string, readonly string[]> | undefined;
  return custom?.[command.id] ?? command.shortcuts ?? [];
}

export function runCommand(id: string): boolean {
  const command = commands().find((item) => item.id === id);
  if (!command || command.enabled?.() === false) return false;
  void command.run();
  return true;
}

const KEY_NAMES: Record<string, string> = {
  " ": "Space",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  Escape: "Esc",
};

/** Name of the pressed combination, in the order `Ctrl+Alt+Shift+Win+key`. */
export function shortcutOf(event: KeyboardEvent): string {
  // The physical key keeps Ctrl+1 and Ctrl+/ working while an input method is active.
  const digit = /^Digit(\d)$/.exec(event.code)?.[1];
  const letter = /^Key([A-Z])$/.exec(event.code)?.[1];
  const key = digit ?? letter ?? KEY_NAMES[event.key] ?? event.key;
  const held = [
    event.ctrlKey && "Ctrl",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Win",
  ].filter((name) => typeof name === "string");
  return [...held, key.length === 1 ? key.toUpperCase() : key].join("+");
}

const isTextField = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable || target.matches("input, textarea, select"));

/** Text fields keep every key that types or edits; only Ctrl, Alt and F keys pass. */
const EDITING = new Set(["Ctrl+A", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+Y", "Ctrl+Z"]);

export function listenForShortcuts(): void {
  const listen = (event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing) return;
    const pressed = shortcutOf(event);
    if (isTextField(event.target)) {
      if (EDITING.has(pressed) || !/^(Ctrl|Alt|F\d)/.test(pressed)) return;
    }
    for (const command of commands()) {
      if (shortcutsOf(command).includes(pressed) && runCommand(command.id)) {
        event.preventDefault();
        return;
      }
    }
  };
  addEventListener("keydown", listen);
}
