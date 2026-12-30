import { Banner, Button, Keys, ScrollArea } from "@goodfiles/kit";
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
  /** Whether the last press began beside the dialog, and not in it. */
  const pressedOutside = useRef(false);

  // Before the next key arrives, so that none is lost.
  useLayoutEffect(() => {
    const element = dialog.current;
    const field = input.current;
    if (!open || calls === 0) element?.close();
    // Asked for again while it is open: the text is marked, ready to be replaced.
    else if (element?.open) field?.select();
    else {
      element?.showModal();
      field?.setSelectionRange(field.value.length, field.value.length);
    }
  }, [open, calls]);

  const onMouseDown = (event: MouseEvent) => {
    pressedOutside.current = event.target === event.currentTarget;
    // The field keeps the keyboard, wherever in the dialog the mouse is used.
    if (event.target !== input.current) event.preventDefault();
  };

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
      {calls > 0 && (
        <>
          <Field input={input} />
          <Content />
          <Footer />
        </>
      )}
    </dialog>
  );
}

function onKeyDown(event: KeyboardEvent, input: RefObject<HTMLInputElement | null>): void {
  // These belong to the input method; the last one only ends its composition.
  if (event.nativeEvent.isComposing || event.keyCode === 229) return;
  const pressed = shortcutOf(event.nativeEvent);
  const target = event.target as Element;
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

function Field({ input }: { input: RefObject<HTMLInputElement | null> }) {
  const { t } = useText();
  const text = useCommandBar((bar) => bar.text);
  const groups = useCommandBar((bar) => bar.groups);
  const current = useCommandBar((bar) => bar.current);
  const narrow = useNarrow();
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
        placeholder={t(narrow ? "command-bar.placeholderShort" : "command-bar.placeholder")}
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
  const { shown, nothing, total, more, failed } = useCommandBar(
    useShallow(({ shown, groups, total, more, failed }) => ({
      shown,
      nothing: shown !== "" && groups.length === 0 && !more,
      total,
      more,
      failed,
    })),
  );
  const empty = failed ? <Failed /> : <Nothing text={shown} />;
  return (
    <>
      {nothing ? empty : <Results />}
      <p className={css.announced} role="status">
        {shown !== "" &&
          !more &&
          (nothing && failed
            ? t("command-bar.failedTitle")
            : t("command-bar.found", { count: total }))}
      </p>
    </>
  );
}

function Results() {
  const { t } = useText();
  const { groups, current, shown, failed, chosen } = useCommandBar(
    useShallow(({ groups, current, shown, failed, chosen }) => ({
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

  useLayoutEffect(() => {
    const timer = setTimeout(() => void loadPictures(items), REST_MS);
    return () => clearTimeout(timer);
  }, [items]);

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
      {!narrow && <Preview item={items[at]} />}
    </div>
  );
}

/** Pictures are read once the list has not changed for so long. */
const REST_MS = Number.parseInt(tokens.delay.preview, 10);

/** So much of a long search fits in the title. */
const TITLE_LENGTH = 24;

function Nothing({ text }: { text: string }) {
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
      <p className={css.nothingScope}>{t("command-bar.emptyScopeAll")}</p>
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
      <div className={css.again}>
        <Button onClick={searchAgain}>{t("command-bar.retry")}</Button>
      </div>
    </div>
  );
}

/** Keys that can be used now, and what they do. */
function hintsFor(item: Item | undefined): [keys: string, label: string][] {
  if (!item) return [["Esc", "clear"]];
  if (item.kind !== "file") {
    return [
      ["↑+↓", "select"],
      ["Enter", item.kind === "history" ? "search" : "run"],
    ];
  }
  return [
    ["↑+↓", "select"],
    ["Ctrl+Enter", "location"],
    ["Enter", "open"],
  ];
}

function Footer() {
  const { t } = useText();
  const { shown, groups, total, current, failed } = useCommandBar(
    useShallow(({ shown, groups, total, current, failed }) => ({
      shown,
      groups,
      total,
      current,
      failed,
    })),
  );
  const item = itemsOf(groups).find(({ key }) => key === current);
  return (
    <footer className={css.footer}>
      <span className={css.count}>
        {shown === "" ? (
          <>
            <Info size={15} aria-hidden />
            {t("command-bar.hint")}
          </>
        ) : (
          // Nothing found and not everything searched is no result.
          (total > 0 || !failed) && t("command-bar.count", { count: total })
        )}
      </span>
      {/* From right to left, so that the first ones go when there is no room. */}
      <span className={css.hints}>
        {hintsFor(item)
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
