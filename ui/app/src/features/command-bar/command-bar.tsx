import { Button, Keys, openOnTop, ScrollArea, Spinner } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { FileMagnifyingGlass, Info, MagnifyingGlass, WarningCircle } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useShallow } from "zustand/react/shallow";
import { needsKey, shortcutOf } from "../../core/commands";
import { useText } from "../../core/environment";
import { locationAt, useLocations } from "../../core/locations";
import { folderName } from "../../core/navigation";
import { isSet } from "../search/conditions";
import { ConditionsRow } from "../search/conditions-row";
import { SearchNotice, useNoticeText } from "../search/notice";
import css from "./command-bar.module.css";
import type { ActionItem, Item } from "./items";
import { loadPictures } from "./pictures";
import { beginningOf, parentFolder } from "./place-text";
import { Preview } from "./preview";
import { Row } from "./row";
import {
  type Asked,
  clearHistory,
  closeCommandBar,
  isBehind,
  isShortcut,
  isStopped,
  itemsOf,
  itemWithShortcut,
  run,
  runCurrent,
  searchAgain,
  setConditions,
  setContents,
  setText,
  step,
  useCommandBar,
} from "./store";

const LIST = "command-bar-list";
const optionId = (index: number) => `command-bar-option-${index}`;

/** Narrower than this, there is no room for the preview; the style sheet says the same. */
const narrowQuery = matchMedia("(max-width: 939px)");
const watchNarrow = (changed: () => void) => {
  narrowQuery.addEventListener("change", changed);
  return () => narrowQuery.removeEventListener("change", changed);
};

/** What floats above the bar and is closed by a press elsewhere. */
const OPENED = ":is([role='menu'], [role='dialog']):popover-open";
/** Where a press also does what it does without a menu: in what floats, and on the conditions. */
const KEEPS_CLICKS = "[popover], [role='toolbar'], input";

const useNarrow = () => useSyncExternalStore(watchNarrow, () => narrowQuery.matches);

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
      <Conditions onLeft={() => input.current?.focus()} />
      <Content input={input} />
      <Footer />
    </dialog>
  );
}

function Conditions({ onLeft }: { onLeft: () => void }) {
  const conditions = useCommandBar((bar) => bar.conditions);
  return (
    <ConditionsRow
      conditions={conditions}
      onChange={setConditions}
      onFocused={(focused) => useCommandBar.setState({ focused })}
      onLeft={onLeft}
    />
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
        aria-controls={LIST}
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

function Content({ input }: { input: RefObject<HTMLInputElement | null> }) {
  const { t } = useText();
  // Typing alone draws nothing here, only what it finds.
  const { shown, nothing, total, more, failed, notice, searching } = useCommandBar(
    useShallow(({ shown, groups, total, more, failed, notice, searching }) => ({
      shown,
      nothing: shown !== null && !more && (groups[0]?.id ?? "actions") === "actions",
      total,
      more,
      failed,
      notice,
      searching,
    })),
  );
  const said = useNoticeText(notice);
  // Every percent would be read out.
  const spoken = useNoticeText(
    notice?.kind === "rebuilding" ? { ...notice, progress: null } : notice,
  );
  // Each time, as the button that had the keyboard can be gone with its notice or the whole list.
  useLayoutEffect(() => {
    if (useCommandBar.getState().open && document.activeElement === document.body) {
      input.current?.focus();
    }
  });
  const settled = shown !== null && !more && !searching;
  return (
    <>
      {!nothing || !shown ? (
        <Results />
      ) : failed ? (
        <Failed />
      ) : (
        <Nothing asked={shown} said={notice?.kind === "notIndexed" ? null : said} />
      )}
      <p className={css.announced} role="status">
        {searching && t("command-bar.searching")}
        {settled &&
          t(nothing && failed ? "command-bar.failedTitle" : "command-bar.found", { count: total })}
      </p>
      <p className={css.announced} role="status">
        {settled && !(nothing && failed) && spoken}
      </p>
    </>
  );
}

function Results() {
  const { t } = useText();
  const { open, groups, current, shown, notice, chosen } = useCommandBar(
    useShallow(({ open, groups, current, shown, notice, chosen }) => ({
      open,
      groups,
      current,
      shown,
      notice,
      chosen,
    })),
  );
  const narrow = useNarrow();
  const scroller = useRef<HTMLDivElement>(null);
  const items = useMemo(() => itemsOf(groups), [groups]);
  const at = items.findIndex(({ key }) => key === current);

  // Before drawing, so that the current item is never seen outside the list.
  useLayoutEffect(() => {
    const view = scroller.current;
    if (!view) return;
    // With its heading, and with the space below the last one.
    if (at <= 0) view.scrollTop = 0;
    else if (at === items.length - 1) view.scrollTop = view.scrollHeight;
    else if (chosen) document.getElementById(optionId(at))?.scrollIntoView({ block: "nearest" });
  }, [at, items, chosen]);

  // Only for rows that can be seen or are next, once the list has stood still for a moment.
  useLayoutEffect(() => {
    const view = scroller.current;
    if (!view || !open) return;
    const leaving = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const load = () => {
      const { top, bottom, height } = view.getBoundingClientRect();
      const near = items.filter((_, index) => {
        const row = document.getElementById(optionId(index))?.getBoundingClientRect();
        return row && row.bottom > top - height / 2 && row.top < bottom + height / 2;
      });
      void loadPictures(near, leaving.signal);
    };
    const wait = () => {
      clearTimeout(timer);
      timer = setTimeout(load, REST_MS);
    };
    wait();
    view.addEventListener("scroll", wait, { passive: true });
    return () => {
      leaving.abort();
      clearTimeout(timer);
      view.removeEventListener("scroll", wait);
    };
  }, [items, open]);

  // The rows of the same search move with it, without a transition.
  const kind = notice?.kind;
  const { text, conditions, contents } = shown ?? {};
  const moved = useRef({ kind, text, conditions, contents, at: Number.NEGATIVE_INFINITY });
  useLayoutEffect(() => {
    const before = moved.current;
    const same =
      before.text === text && before.conditions === conditions && before.contents === contents;
    const at = same && before.kind !== kind ? performance.now() : before.at;
    moved.current = { kind, text, conditions, contents, at: same ? at : Number.NEGATIVE_INFINITY };
  }, [kind, text, conditions, contents]);
  /** The press may have been meant for the row that was there before. */
  const missed = useRef(false);

  // Counted, not named by their item: the next results are drawn into the same rows.
  let index = 0;
  return (
    <div className={css.columns}>
      <ScrollArea scroller={scroller} className={css.scroller}>
        <div className={css.list}>
          {notice && (
            <div className={css.banner}>
              <SearchNotice key={notice.kind} notice={notice} searchAgain={searchAgain} />
            </div>
          )}
          {groups[0]?.id === "history" && (
            <button type="button" className={css.clear} onClick={() => void clearHistory()}>
              {t("command-bar.clearHistory")}
            </button>
          )}
          <div
            id={LIST}
            role="listbox"
            aria-label={t("command-bar.results")}
            onPointerDownCapture={() => {
              missed.current = performance.now() - moved.current.at < MOVED_MS;
            }}
            onClickCapture={(event) => {
              if (missed.current) event.stopPropagation();
              missed.current = false;
            }}
          >
            {groups.map(({ id, items: rows }) => (
              <div key={id} role="group" aria-labelledby={`command-bar-group-${id}`}>
                <h2 id={`command-bar-group-${id}`} className={css.heading}>
                  {t(`command-bar.group.${id}`)}
                </h2>
                {rows.map((item, row) => (
                  <Row
                    // biome-ignore lint/suspicious/noArrayIndexKey: see above
                    key={row}
                    id={optionId(index++)}
                    item={item}
                    current={item.key === current}
                    detailed={shown !== null}
                  />
                ))}
              </div>
            ))}
          </div>
        </div>
      </ScrollArea>
      {!narrow && items.length > 0 && <Preview item={items[at]} open={open} />}
    </div>
  );
}

/** So long the mouse chooses nothing. */
const MOVED_MS = 500;

const REST_MS = Number.parseInt(tokens.delay.preview, 10);

/** So much of a long search fits in the title. */
const TITLE_LENGTH = 24;

/** `said`: what is more important to know than where was searched. */
function Nothing({ asked, said }: { asked: Asked; said: string | null }) {
  const { t } = useText();
  const { groups, current } = useCommandBar(
    useShallow(({ groups, current }) => ({ groups, current })),
  );
  const locations = useLocations(({ items }) => items);
  const { within } = asked.conditions;
  const query = beginningOf(asked.text.trim(), TITLE_LENGTH);
  const scroller = useRef<HTMLDivElement>(null);
  const items = itemsOf(groups);
  const at = items.findIndex(({ key }) => key === current);
  useLayoutEffect(() => {
    if (at >= 0) document.getElementById(optionId(at))?.scrollIntoView({ block: "nearest" });
  }, [at]);
  return (
    <div className={css.nothing}>
      <span className={css.badge}>
        <MagnifyingGlass size={28} aria-hidden />
      </span>
      <h2 className={css.nothingTitle}>
        {query ? t("command-bar.emptyTitle", { query }) : t("command-bar.noneMeets")}
      </h2>
      <p className={css.nothingScope}>
        {said ??
          (within === null
            ? t("command-bar.emptyScopeAll")
            : t("command-bar.emptyScope", {
                folder: locationAt(within, locations)?.label ?? folderName(within),
              }))}
      </p>
      {items.length > 0 && (
        <ScrollArea scroller={scroller} className={css.ways}>
          <div
            id={LIST}
            role="listbox"
            aria-label={t("command-bar.actions")}
            className={css.actions}
          >
            {items.map(
              (item, index) =>
                item.kind === "action" && (
                  <Action
                    key={item.key}
                    id={optionId(index)}
                    item={item}
                    current={item.key === current}
                  />
                ),
            )}
          </div>
        </ScrollArea>
      )}
    </div>
  );
}

function Action({ id, item, current }: { id: string; item: ActionItem; current: boolean }) {
  const { t, has } = useText();
  const { icon: Glyph, shortcut } = item;
  const text = `command-bar.action.${item.id}Text`;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the field handles all keys
    <div
      id={id}
      role="option"
      aria-selected={current}
      className={css.action}
      onClick={() => run(item)}
    >
      <Glyph size={20} aria-hidden />
      <span className={css.actionText}>
        <strong>{t(`command-bar.action.${item.id}`)}</strong>
        {has(text) && <span>{t(text)}</span>}
      </span>
      {shortcut && <Keys shortcut={shortcut} />}
    </div>
  );
}

/** Nothing could be searched. With some results, a banner above them says so instead. */
function Failed() {
  const { t } = useText();
  return (
    <div className={css.nothing}>
      <span className={css.badge}>
        <WarningCircle size={28} aria-hidden />
      </span>
      <h2 className={css.nothingTitle}>{t("command-bar.failedTitle")}</h2>
      <p className={css.nothingScope}>{t("command-bar.failedText")}</p>
      <div className={css.again}>
        <Button onClick={searchAgain}>{t("search.retry")}</Button>
      </div>
    </div>
  );
}

/** While a condition has the keyboard, or its choices. */
const conditionHints = (opened: boolean, set: boolean): [keys: string, label: string][] =>
  opened
    ? [["Esc", "close"]]
    : [
        ["←+→", "select"],
        ...(set ? [["Delete", "remove"] as [string, string]] : []),
        ["Enter", "change"],
      ];

/** Keys that can be used now, and what they do. */
function hintsFor(
  item: Item | undefined,
  { typed, stopped }: { typed: boolean; stopped: boolean },
): [keys: string, label: string][] {
  const esc: [string, string] = ["Esc", typed ? "clear" : "close"];
  if (stopped) return [["Enter", "retry"], esc];
  if (!item) return [esc];
  if (item.kind !== "file") {
    return [
      ["↑+↓", "select"],
      ["Enter", item.kind === "history" ? "search" : "run"],
    ];
  }
  return [
    ["↑+↓", "select"],
    // A drive is in no folder.
    ...(parentFolder(item.path) ? [["Ctrl+Enter", "location"] as [string, string]] : []),
    ["Enter", "open"],
  ];
}

function Footer() {
  const { t } = useText();
  const { shown, groups, current, typed, stopped, behind, focused, opened, set } = useCommandBar(
    useShallow((bar) => ({
      shown: bar.shown,
      groups: bar.groups,
      current: bar.current,
      typed: bar.text !== "",
      stopped: isStopped(bar),
      behind: bar.searching && isBehind(bar),
      focused: bar.focused !== null,
      opened: bar.focused === "opened",
      set: bar.focused !== null && bar.focused !== "opened" && isSet(bar.conditions, bar.focused),
    })),
  );
  // While the list still belongs to an earlier text, Enter waits for the new one.
  const item = behind ? undefined : itemsOf(groups).find(({ key }) => key === current);
  const hints = focused ? conditionHints(opened, set) : hintsFor(item, { typed, stopped });
  const [last, ...others] = hints.toReversed();
  const hint = ([keys, label]: [string, string]) => (
    <span key={label} className={css.hint}>
      <Keys shortcut={keys} />
      <span>{t(`command-bar.key.${label}`)}</span>
    </span>
  );
  return (
    <footer className={css.footer}>
      <span className={css.count}>
        {behind ? <Searching /> : shown === null ? <Start /> : <Count />}
        <Ignored />
      </span>
      {/* The first ones go when there is no room, the last one never does. */}
      <span className={css.hints}>{others.map(hint)}</span>
      {last && hint(last)}
    </footer>
  );
}

const TYPING_MS = 500;
const NONE: readonly string[] = [];

/** Conditions that are not understood, once typing has stopped: until then one can be complete. */
function Ignored() {
  const { t } = useText();
  const text = useCommandBar((bar) => bar.text);
  const ignored = useCommandBar((bar) => (isBehind(bar) ? NONE : bar.ignored));
  const [rested, setRested] = useState<string | null>(null);
  useEffect(() => {
    const timer = setTimeout(() => setRested(text), TYPING_MS);
    return () => clearTimeout(timer);
  }, [text]);
  const list = rested === text ? ignored : NONE;
  const conditions = list.reduce(
    (before, next, at) =>
      at === 0
        ? next
        : at === list.length - 1
          ? t("command-bar.listEnd", { before, last: next })
          : t("command-bar.listMiddle", { before, next }),
    "",
  );
  const said = conditions && t("command-bar.ignored", { conditions });
  return (
    <span role="status" className={css.ignored} title={said || undefined}>
      {said}
    </span>
  );
}

function Searching() {
  const { t } = useText();
  return (
    <>
      <Spinner />
      <span>{t("command-bar.searching")}</span>
    </>
  );
}

function Start() {
  const { t } = useText();
  const contents = useCommandBar((bar) => bar.contents);
  return (
    <>
      <Info size={15} aria-hidden />
      <span>{t(contents ? "command-bar.action.searchContentsText" : "command-bar.hint")}</span>
    </>
  );
}

function Count() {
  const { t } = useText();
  const { groups, total, more, failed, searching } = useCommandBar(
    useShallow(({ groups, total, more, failed, searching }) => ({
      groups,
      total,
      more,
      failed,
      searching,
    })),
  );
  if (searching) {
    return (
      <>
        <Spinner />
        <span>
          {total > 0
            ? t("command-bar.searchingFound", { count: total })
            : t("command-bar.searching")}
        </span>
      </>
    );
  }
  // Nothing found and not everything searched is no result.
  if (total === 0 && (failed || more)) return null;
  const listed = itemsOf(groups).length;
  return (
    <span>
      {listed < total
        ? t("command-bar.countListed", { listed, count: total })
        : t("command-bar.count", { count: total })}
    </span>
  );
}
