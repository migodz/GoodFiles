import { Banner, Button, Keys, openOnTop, ScrollArea, Spinner } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { Info, MagnifyingGlass, WarningCircle } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  useLayoutEffect,
  useMemo,
  useRef,
  useSyncExternalStore,
} from "react";
import { useShallow } from "zustand/react/shallow";
import { needsKey, shortcutOf } from "../../core/commands";
import { useText } from "../../core/environment";
import css from "./command-bar.module.css";
import type { Item } from "./items";
import { loadPictures } from "./pictures";
import { parentFolder } from "./place-text";
import { Preview } from "./preview";
import { Row } from "./row";
import {
  clearHistory,
  closeCommandBar,
  itemsOf,
  itemWithShortcut,
  run,
  runCurrent,
  searchAgain,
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

const useNarrow = () => useSyncExternalStore(watchNarrow, () => narrowQuery.matches);

/** Searches files, commands and settings from anywhere. */
export function CommandBar() {
  const { t } = useText();
  const open = useCommandBar((bar) => bar.open);
  const calls = useCommandBar((bar) => bar.calls);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const close = useRef<() => void>(undefined);
  /** Whether the last press began beside the dialog, and not in it. */
  const pressedOutside = useRef(false);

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
      onClose={closeCommandBar}
      onKeyDown={(event) => onKeyDown(event, input)}
      onMouseDown={onMouseDown}
      onClick={(event) => {
        if (pressedOutside.current && event.target === event.currentTarget) closeCommandBar();
        // A button that was pressed with the keyboard can be gone now.
        else if (useCommandBar.getState().open) input.current?.focus();
      }}
    >
      <Field input={input} />
      <Content />
      <Footer />
    </dialog>
  );
}

function onKeyDown(event: KeyboardEvent, input: RefObject<HTMLInputElement | null>): void {
  // These belong to the input method; the last one only ends its composition.
  if (event.nativeEvent.isComposing || event.keyCode === 229) return;
  const pressed = shortcutOf(event.nativeEvent);
  const target = event.target as Element;
  if (pressed === "Tab" || pressed === "Shift+Tab") {
    event.preventDefault();
    stepFocus(event.currentTarget, pressed === "Tab" ? 1 : -1);
    return;
  }
  if (target !== input.current && needsKey(target, pressed)) return;
  // One press runs or closes one thing.
  const once = (action: () => void) => {
    if (!event.repeat) action();
  };
  if (pressed === "Down") step(1);
  else if (pressed === "Up") step(-1);
  else if (pressed === "Enter") once(() => runCurrent());
  else if (pressed === "Ctrl+Enter") once(() => runCurrent("location"));
  else if (pressed === "Esc") {
    once(() => (useCommandBar.getState().text ? setText("") : closeCommandBar()));
    input.current?.focus();
  } else {
    if (needsKey(target, pressed)) return;
    const item = itemWithShortcut(pressed);
    if (!item) return;
    once(() => run(item));
  }
  event.preventDefault();
}

/** Around the field and the buttons. The list is no stop: the arrow keys choose in it. */
function stepFocus(dialog: Element, by: 1 | -1): void {
  const stops = [...dialog.querySelectorAll<HTMLElement>("input, button:not(:disabled)")];
  const at = stops.indexOf(document.activeElement as HTMLElement);
  stops[(Math.max(at, 0) + by + stops.length) % stops.length]?.focus();
}

function Field({ input }: { input: RefObject<HTMLInputElement | null> }) {
  const { t } = useText();
  const text = useCommandBar((bar) => bar.text);
  const groups = useCommandBar((bar) => bar.groups);
  const current = useCommandBar((bar) => bar.current);
  const at = itemsOf(groups).findIndex(({ key }) => key === current);
  return (
    <div className={css.field}>
      <MagnifyingGlass size={20} aria-hidden />
      <input
        ref={input}
        className={css.input}
        type="text"
        role="combobox"
        aria-label={t("command-bar.label")}
        aria-autocomplete="list"
        aria-expanded={groups.length > 0}
        aria-controls={LIST}
        aria-activedescendant={at < 0 ? undefined : optionId(at)}
        autoComplete="off"
        spellCheck={false}
        placeholder={t("command-bar.placeholder")}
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

function Content() {
  const { t } = useText();
  // Typing alone draws nothing here, only what it finds.
  const { shown, nothing, total, more, failed, incomplete, searching } = useCommandBar(
    useShallow(({ shown, groups, total, more, failed, incomplete, searching }) => ({
      shown,
      nothing: shown !== "" && groups.length === 0 && !more,
      total,
      more,
      failed,
      incomplete,
      searching,
    })),
  );
  const settled = shown !== "" && !more && !searching;
  const empty = failed ? <Failed /> : <Nothing text={shown} incomplete={incomplete} />;
  return (
    <>
      {nothing ? empty : <Results />}
      <p className={css.announced} role="status">
        {searching && t("command-bar.searching")}
        {settled &&
          t(nothing && failed ? "command-bar.failedTitle" : "command-bar.found", { count: total })}
      </p>
      <p className={css.announced} role="status">
        {settled && incomplete && t("command-bar.indexing")}
      </p>
    </>
  );
}

function Results() {
  const { t } = useText();
  const { open, groups, current, shown, failed, chosen } = useCommandBar(
    useShallow(({ open, groups, current, shown, failed, chosen }) => ({
      open,
      groups,
      current,
      shown,
      failed,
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

  // Counted, not named by their item: the next results are drawn into the same rows.
  let index = 0;
  return (
    <div className={css.columns}>
      <ScrollArea scroller={scroller} className={css.scroller}>
        <div className={css.list}>
          {failed && (
            <div className={css.banner}>
              <Banner
                icon={WarningCircle}
                title={t("command-bar.stoppedEarly")}
                tone="warning"
                actions={<Button onClick={searchAgain}>{t("command-bar.retry")}</Button>}
              />
            </div>
          )}
          {groups[0]?.id === "history" && (
            <button type="button" className={css.clear} onClick={() => void clearHistory()}>
              {t("command-bar.clearHistory")}
            </button>
          )}
          <div id={LIST} role="listbox" aria-label={t("command-bar.results")}>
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
                    detailed={shown !== ""}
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

const REST_MS = Number.parseInt(tokens.delay.preview, 10);

/** So much of a long search fits in the title. */
const TITLE_LENGTH = 24;

function Nothing({ text, incomplete }: { text: string; incomplete: boolean }) {
  const { t } = useText();
  const letters = [...text.trim()];
  const query =
    letters.length > TITLE_LENGTH
      ? `${letters.slice(0, TITLE_LENGTH).join("")}…`
      : letters.join("");
  return (
    <div className={css.nothing}>
      <span className={css.badge}>
        <MagnifyingGlass size={28} aria-hidden />
      </span>
      <h2 className={css.nothingTitle}>{t("command-bar.emptyTitle", { query })}</h2>
      <p className={css.nothingScope}>
        {t(incomplete ? "command-bar.indexing" : "command-bar.emptyScopeAll")}
      </p>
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
        <Button onClick={searchAgain}>{t("command-bar.retry")}</Button>
      </div>
    </div>
  );
}

/** Keys that can be used now, and what they do. */
function hintsFor(item: Item | undefined, typed: boolean): [keys: string, label: string][] {
  if (!item) return [["Esc", typed ? "clear" : "close"]];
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
  const { shown, groups, current, typed, behind } = useCommandBar(
    useShallow(({ shown, groups, current, text, searching }) => ({
      shown,
      groups,
      current,
      typed: text !== "",
      behind: searching && text !== shown,
    })),
  );
  // While the list still belongs to an earlier text, Enter waits for the new one.
  const item = behind ? undefined : itemsOf(groups).find(({ key }) => key === current);
  return (
    <footer className={css.footer}>
      <span className={css.count}>
        {behind ? <Searching /> : shown === "" ? <Start /> : <Count />}
      </span>
      {/* From right to left, so that the first ones go when there is no room. */}
      <span className={css.hints}>
        {hintsFor(item, typed)
          .toReversed()
          .map(([keys, label]) => (
            <span key={label} className={css.hint}>
              <Keys shortcut={keys} />
              <span>{t(`command-bar.key.${label}`)}</span>
            </span>
          ))}
      </span>
    </footer>
  );
}

function Searching() {
  const { t } = useText();
  return (
    <>
      <Spinner />
      {t("command-bar.searching")}
    </>
  );
}

function Start() {
  const { t } = useText();
  return (
    <>
      <Info size={15} aria-hidden />
      {t("command-bar.hint")}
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
        {t("command-bar.searchingFound", { count: total })}
      </>
    );
  }
  // Nothing found and not everything searched is no result.
  if (total === 0 && (failed || more)) return null;
  const listed = itemsOf(groups).length;
  return listed < total
    ? t("command-bar.countListed", { listed, count: total })
    : t("command-bar.count", { count: total });
}
