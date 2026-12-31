import { Keys, openOnTop } from "@goodfiles/kit";
import { FileMagnifyingGlass, MagnifyingGlass } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { needsKey, shortcutOf } from "../../core/commands";
import { useText } from "../../core/environment";
import { later } from "../../core/later";
import css from "./command-bar.module.css";
import { LIST_ID, optionId } from "./items";
import {
  closeCommandBar,
  isShortcut,
  itemsOf,
  itemWithShortcut,
  run,
  runCurrent,
  setContents,
  setText,
  step,
  useCommandBar,
} from "./store";

/** All but the field, which has to be there for the first key. */
const Body = later(
  () =>
    import("./body").then((m) => {
      read = true;
      return m.Body;
    }),
  closeCommandBar,
);
/** Until it was read, it leaves when the bar closes, so that opening it tries again. */
let read = false;

/** What floats above the bar and is closed by a press elsewhere. */
const OPENED = ":is([role='menu'], [role='dialog']):popover-open";
/** Where a press also does what it does without a menu: in what floats, and on the conditions. */
const KEEPS_CLICKS = "[popover], [role='toolbar'], input";

/** Searches files, commands and settings from anywhere. */
export function CommandBar() {
  const { t } = useText();
  const open = useCommandBar((bar) => bar.open);
  const calls = useCommandBar((bar) => bar.calls);
  const contents = useCommandBar((bar) => bar.contents);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const close = useRef<() => void>(undefined);
  /** Whether the last press began beside the dialog, and not in it. */
  const pressedOutside = useRef(false);
  /** Whether it closes a menu, and nothing else. */
  const closesMenu = useRef(false);

  // Before the next key arrives, so that none is lost.
  // biome-ignore lint/correctness/useExhaustiveDependencies: each call counts
  useLayoutEffect(() => {
    const element = dialog.current;
    const field = input.current;
    if (!open) {
      close.current?.();
      close.current = undefined;
      // When what had the keyboard before is gone, such as the floating sidebar, the field keeps
      // it for as long as it can be seen.
      field?.blur();
    }
    // Asked for again while it is open: the text is marked, ready to be replaced.
    else if (element?.open) field?.select();
    else if (element) {
      close.current = openOnTop(element);
      field?.setSelectionRange(field.value.length, field.value.length);
    }
  }, [open, calls]);

  // What is typed next, or Enter, is meant for the new results.
  // biome-ignore lint/correctness/useExhaustiveDependencies: each change counts
  useLayoutEffect(() => {
    if (dialog.current?.open) input.current?.focus();
  }, [contents]);

  useEffect(() => {
    // Listens before the menu does, which is closed by the same press.
    const press = () => {
      closesMenu.current = dialog.current?.querySelector(OPENED) != null;
    };
    addEventListener("pointerdown", press, { capture: true, passive: true });
    return () => removeEventListener("pointerdown", press, { capture: true });
  }, []);

  const onMouseDown = (event: MouseEvent) => {
    pressedOutside.current = event.target === event.currentTarget;
    // The field keeps the keyboard, wherever in the dialog the mouse is used.
    if (event.target !== input.current) event.preventDefault();
  };

  // Not in the page before it is needed.
  if (calls === 0) return null;
  return (
    <dialog
      ref={dialog}
      className={css.dialog}
      aria-label={t("command-bar.label")}
      // It is told late: a command may have opened the bar again by now.
      onClose={() => !dialog.current?.open && closeCommandBar()}
      onKeyDown={(event) => onKeyDown(event, input)}
      onClickCapture={(event) => {
        const target = event.target as Element;
        if (closesMenu.current && event.detail > 0 && !target.closest(KEEPS_CLICKS)) {
          event.stopPropagation();
        }
      }}
      onMouseDown={onMouseDown}
      onClick={(event) => {
        if (pressedOutside.current && event.target === event.currentTarget) closeCommandBar();
        // A button that was pressed with the keyboard can be gone now.
        else if (useCommandBar.getState().open) input.current?.focus();
      }}
    >
      <Field input={input} />
      {(open || read) && <Body input={input} />}
    </dialog>
  );
}

function onKeyDown(event: KeyboardEvent, input: RefObject<HTMLInputElement | null>): void {
  // Whoever types means the field. It has the keyboard before the letter arrives.
  const types = event.key.length === 1 && event.key !== " " && !event.ctrlKey && !event.metaKey;
  const edits = (types && !event.altKey) || event.key === "Backspace" || event.keyCode === 229;
  if (edits && event.target !== input.current) {
    input.current?.focus();
    return;
  }
  // These belong to the input method; the last one only ends its composition.
  if (event.nativeEvent.isComposing || event.keyCode === 229) return;
  const pressed = shortcutOf(event.nativeEvent);
  const target = event.target as Element;
  if (pressed === "Tab" || pressed === "Shift+Tab") {
    event.preventDefault();
    stepFocus(event.currentTarget, pressed === "Tab" ? 1 : -1);
    return;
  }
  // The mark before the text goes like a letter.
  if (pressed === "Backspace" && input.current?.value === "") {
    if (!event.repeat) setContents(false);
    event.preventDefault();
    return;
  }
  if (target !== input.current && needsKey(target, pressed)) return;
  // One press runs or closes one thing.
  const once = (action: () => void) => {
    if (!event.repeat) action();
  };
  if (pressed === "Down" || pressed === "Up") {
    step(pressed === "Down" ? 1 : -1);
    // Enter means the result now.
    input.current?.focus();
  } else if (pressed === "Enter") once(() => runCurrent());
  else if (pressed === "Ctrl+Enter") once(() => runCurrent("location"));
  else if (pressed === "Esc") {
    once(() => (useCommandBar.getState().text ? setText("") : closeCommandBar()));
    input.current?.focus();
  } else {
    if (needsKey(target, pressed)) return;
    const item = itemWithShortcut(pressed);
    // A shortcut that is held would otherwise count as pressed again.
    if (!item && !(event.repeat && isShortcut(pressed))) return;
    if (item) once(() => run(item));
  }
  event.preventDefault();
}

/** Around the field and the buttons. The list is no stop: the arrow keys choose in it. */
function stepFocus(dialog: Element, by: 1 | -1): void {
  const stops = [
    ...dialog.querySelectorAll<HTMLElement>("input, button:not(:disabled, [tabindex='-1'])"),
  ];
  const at = stops.indexOf(document.activeElement as HTMLElement);
  stops[(Math.max(at, 0) + by + stops.length) % stops.length]?.focus();
}

function Field({ input }: { input: RefObject<HTMLInputElement | null> }) {
  const { t } = useText();
  const text = useCommandBar((bar) => bar.text);
  const groups = useCommandBar((bar) => bar.groups);
  const current = useCommandBar((bar) => bar.current);
  const contents = useCommandBar((bar) => bar.contents);
  const at = itemsOf(groups).findIndex(({ key }) => key === current);
  // While the window starts, `useCommandBar` begins to listen only a while after drawing. A key
  // that comes before would be lost, as React puts back the text that it has drawn.
  const [, hear] = useState(false);
  useLayoutEffect(() => useCommandBar.subscribe(() => hear(true)), []);
  return (
    <div className={css.field}>
      <MagnifyingGlass size={20} aria-hidden />
      {contents && (
        <span className={css.mode} aria-hidden>
          <FileMagnifyingGlass size={16} />
          {t("command-bar.action.searchContents")}
        </span>
      )}
      <input
        ref={input}
        className={css.input}
        type="text"
        role="combobox"
        aria-label={t(contents ? "command-bar.action.searchContents" : "command-bar.label")}
        aria-autocomplete="list"
        aria-expanded={groups.length > 0}
        aria-controls={LIST_ID}
        aria-activedescendant={at < 0 ? undefined : optionId(at)}
        autoComplete="off"
        spellCheck={false}
        placeholder={t(contents ? "command-bar.placeholderContents" : "command-bar.placeholder")}
        value={text}
        // While an input method is composing, the letters are not yet what is meant.
        onChange={({ target, nativeEvent }) =>
          setText(target.value, (nativeEvent as InputEvent).isComposing)
        }
        onCompositionEnd={({ currentTarget }) => setText(currentTarget.value)}
      />
      <Keys shortcut="Esc" />
    </div>
  );
}
