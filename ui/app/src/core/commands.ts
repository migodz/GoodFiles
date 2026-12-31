// Every action has one entry here: shortcuts, menus and the command bar all start from it.
import { useCallback, useSyncExternalStore } from "react";
import { type CommandSpec, features } from "./feature";
import { showError } from "./notice";
import { useSettings } from "./settings";

export const commands = (): readonly CommandSpec[] => features().flatMap((f) => f.commands ?? []);

/** Changed shortcuts by command, `{ "folder.refresh": ["F6"] }`. */
const CUSTOM = "shortcuts.custom";

export function shortcutsOf(command: CommandSpec): readonly string[] {
  const custom = useSettings.getState()[CUSTOM] as Record<string, readonly string[]> | undefined;
  return custom?.[command.id] ?? command.shortcuts ?? [];
}

/** First shortcut of a command, as it is now. */
export const useShortcut = (id: string | undefined): string | undefined =>
  useSettings(() => {
    const command = id === undefined ? undefined : findCommand(id);
    return command && shortcutsOf(command)[0];
  });

export const findCommand = (id: string): CommandSpec | undefined =>
  commands().find((item) => item.id === id);

const isEnabled = (command: CommandSpec | undefined): command is CommandSpec =>
  command !== undefined && command.enabled?.() !== false;

/** Whether the command can run now. Follows the stores that the command names in `watch`. */
export function useCommandEnabled(id: string): boolean {
  const subscribe = useCallback(
    (changed: () => void) => {
      const stops = findCommand(id)?.watch?.map((store) => store.subscribe(changed)) ?? [];
      return () => {
        for (const stop of stops) stop();
      };
    },
    [id],
  );
  return useSyncExternalStore(subscribe, () => isEnabled(findCommand(id)));
}

/** Returns false when the command does not apply now. A failure is shown to the user. */
export function runCommand(id: string): boolean {
  const command = findCommand(id);
  if (!isEnabled(command)) return false;
  (async () => command.run())().catch(showError);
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
  // Letters follow the keyboard layout. While an input method or another script is active,
  // the key has no Latin letter and its position decides. Digits need Shift on some layouts.
  const digit = /^Digit(\d)$/.exec(event.code)?.[1];
  const letter = /^[a-z]$/i.exec(event.key)?.[0] ?? /^Key([A-Z])$/.exec(event.code)?.[1];
  const key = digit ?? letter ?? KEY_NAMES[event.key] ?? event.key;
  const held = [
    event.ctrlKey && "Ctrl",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Win",
  ].filter((name) => typeof name === "string");
  return [...held, key.length === 1 ? key.toUpperCase() : key].join("+");
}

/** Text fields keep every key that types or edits; only Ctrl, Alt and F keys pass. */
const EDITING = new Set([
  "Ctrl+A",
  "Ctrl+C",
  "Ctrl+V",
  "Ctrl+X",
  "Ctrl+Y",
  "Ctrl+Z",
  "Ctrl+Shift+Z",
  "Ctrl+Insert",
]);
/** What presses a button, or changes a switch, a choice or a slider. */
const PRESSING = /^(Shift\+)?(Enter|Space)$/;
const CHANGING = /^(Shift\+)?(Up|Down|Left|Right|Home|End|PageUp|PageDown)$/;

/** Whether what has the keyboard needs the pressed combination for itself. */
export function needsKey(
  target: { matches: (selector: string) => boolean } | null,
  pressed: string,
): boolean {
  const is = (selector: string) => target?.matches(selector) === true;
  if (is("input:is([type='checkbox'], [type='radio'], [type='range']), [role='radio']")) {
    return PRESSING.test(pressed) || CHANGING.test(pressed);
  }
  if (is("input, textarea, select, [contenteditable]")) {
    return EDITING.has(pressed) || !/^(Ctrl|Alt|(Shift\+)?F\d)/.test(pressed);
  }
  return is("button, a[href]") && PRESSING.test(pressed);
}

/** Mouse buttons on the side, by number. */
const MOUSE: Record<number, string> = { 3: "frame.back", 4: "frame.forward" };

const isText = (target: EventTarget | null): boolean =>
  target instanceof Element &&
  target.matches("input, textarea, [contenteditable]") &&
  !target.matches("[type='checkbox'], [type='radio'], [type='range']");

/** In the page itself, or nowhere in particular. The bars around it have their own keys. */
const isInFiles = (target: EventTarget | null): boolean =>
  !(target instanceof Element) ||
  target === document.body ||
  target.closest("[data-scroll-area]") !== null;

const dialogOpen = () => document.querySelector("dialog:modal") !== null;

export function listenForShortcuts(): void {
  const listen = (event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing) return;
    // One press closes one thing.
    if (event.repeat && event.key === "Escape") return;
    const pressed = shortcutOf(event);
    if (event.target instanceof Element && needsKey(event.target, pressed)) return;
    const behind = dialogOpen();
    for (const command of commands()) {
      if (behind && !command.overDialog?.()) continue;
      if (!shortcutsOf(command).includes(pressed)) continue;
      if (command.within === "files" && !isInFiles(event.target)) continue;
      if (command.within && isText(event.target)) continue;
      // Held down, a key deletes, pastes or creates only once.
      const isHeld = event.repeat && !command.repeats;
      if (isHeld ? isEnabled(command) : runCommand(command.id)) {
        event.preventDefault();
        return;
      }
    }
  };
  addEventListener("keydown", listen);
  addEventListener("mouseup", (event) => {
    const id = MOUSE[event.button];
    if (!id) return;
    event.preventDefault();
    if (!dialogOpen()) runCommand(id);
  });
}
