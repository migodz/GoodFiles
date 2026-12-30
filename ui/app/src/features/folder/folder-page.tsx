import {
  Banner,
  Button,
  EmptyState,
  FileGlyph,
  FileName,
  FolderArt,
  IconButton,
  ProgressBar,
  ScrollArea,
  VirtualRows,
} from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import {
  ArrowClockwise,
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  FolderDashed,
  type Icon,
  LockKey,
  StopCircle,
  WarningCircle,
  WifiSlash,
} from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  memo,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
} from "react";
import { SlotContent } from "../../core/app";
import { runCommand, useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import { keepFocus as keepKeyboard, usesKeyboard } from "../../core/focus";
import { useLocationName } from "../../core/locations";
import type { Place } from "../../core/navigation";
import css from "./folder-page.module.css";
import { formatDate } from "./format-date";
import { breadcrumbsOf } from "./path";
import { PathBar } from "./path-bar";
import {
  chosePosition,
  clearSelection,
  closeFolder,
  descendingNext,
  isReading,
  leaveFolder,
  openFolder,
  openRow,
  parentOf,
  revealCurrent,
  type SelectHow,
  select,
  useFolder,
} from "./store";

/** Height in which the rows fade out above the banner. */
const FADE = 16;

const compactQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compactQuery.addEventListener("change", changed);
  return () => compactQuery.removeEventListener("change", changed);
};

export function FolderPage({ place }: { place: Extract<Place, { kind: "folder" }> }) {
  const { t, number } = useText();
  const folder = useFolder();
  const { path, opened, listing, error, selection } = folder;
  const scroller = useRef<HTMLDivElement>(null);

  // Before the old rows leave the page, while the scroll position can still be read.
  useLayoutEffect(() => {
    void openFolder(place);
    const view = scroller.current;
    return () => leaveFolder(place, view?.scrollTop ?? 0);
  }, [place]);
  // Together with the effect above, so that the page of another tab opens its folder after this.
  useLayoutEffect(() => closeFolder, []);

  // The previous folder stays complete until the next one can be drawn.
  const shown = opened?.path ?? path ?? place.path;
  const [root, ...below] = opened?.breadcrumbs ?? breadcrumbsOf(shown);
  // Title and path show a drive by its own name, as the sidebar does.
  const rootName = useLocationName(root?.path ?? "");
  const crumbs = root ? [{ ...root, label: rootName ?? root.label }, ...below] : [];
  const title = crumbs.at(-1)?.label ?? shown;
  const rows = listing?.rows ?? 0;
  const reading = isReading(folder);
  /** An error stands below the rows, and not in their place. */
  const partly = error !== null && rows > 0;
  return (
    <div className={css.page} style={{ "--covered-bottom": partly ? `${FADE}px` : "0px" }}>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: only keeps the focus where it is */}
      <div className={css.toolbar} onMouseDown={keepFocus}>
        <ToolButton icon={ArrowLeft} command="frame.back" label="frame.command.back" />
        <ToolButton icon={ArrowRight} command="frame.forward" label="frame.command.forward" />
        <ToolButton icon={ArrowClockwise} command="folder.refresh" label="folder.command.refresh" />
        <PathBar crumbs={crumbs} />
        <SlotContent name="toolbar" />
      </div>
      <ScrollArea
        scroller={scroller}
        className={css.scroller}
        onReaderScroll={chosePosition}
        onMouseDown={(event) => {
          const target = event.target as Element;
          if (target.closest("[id^='folder-row']")) return;
          keepFocus(event);
          if (!target.closest("button, [role='row']")) clearSelection();
        }}
      >
        <header className={css.head}>
          <h1 className={css.title}>{title}</h1>
          {/* In one place, so that the rows stay where they are when reading ends. */}
          <span className={`${css.count} ${reading ? css.reading : ""}`} role="status">
            {reading && (
              <span className={css.bar}>
                <ProgressBar value={null} />
              </span>
            )}
            {reading && (rows > 0 ? t("folder.loading", { count: rows }) : t("folder.opening"))}
            {reading && <StopButton />}
            {!reading &&
              rows > 0 &&
              (selection.size > 0
                ? t(error ? "folder.loadedSelected" : "folder.selected", {
                    count: rows,
                    selected: number(selection.size),
                  })
                : t(error ? "folder.loaded" : "folder.items", { count: rows }))}
          </span>
        </header>
        {rows > 0 && <Rows title={title} scroller={scroller} />}
        {reading && rows === 0 && <Placeholder />}
        {error && rows === 0 && <Problem code={error.code} osCode={error.osCode} path={shown} />}
        {listing?.complete && rows === 0 && !error && <Empty />}
      </ScrollArea>
      {partly && <Interrupted code={error.code} osCode={error.osCode} />}
    </div>
  );
}

/**
 * Keys go on working in the list after a press on a button or an empty place. Where a button
 * stands for the list, it keeps the keyboard but does not take it: it would look pressed.
 */
function keepFocus(event: MouseEvent) {
  if ((event.target as Element).closest("input, textarea")) return;
  const list = document.querySelector<HTMLElement>("[data-page-focus]");
  if (!list || (!list.matches("[role='grid']") && document.activeElement !== list)) return;
  event.preventDefault();
  list.focus({ preventScroll: true });
}

function ToolButton(props: { icon: Icon; command: string; label: string }) {
  const { t } = useText();
  return (
    <IconButton
      icon={props.icon}
      label={t(props.label)}
      disabled={!useCommandEnabled(props.command)}
      onClick={() => runCommand(props.command)}
    />
  );
}

/** The list has the keyboard again when a button that had it goes. */
function useKeyboardAfterwards() {
  useEffect(() => () => keepKeyboard(), []);
}

/** Where the list was, its button takes over from it for people who use the keyboard. */
function useKeyboardOnButton() {
  useEffect(() => {
    if (usesKeyboard()) keepKeyboard();
  }, []);
  useKeyboardAfterwards();
}

function StopButton() {
  const { t } = useText();
  useKeyboardAfterwards();
  return (
    <Button size="small" onClick={() => runCommand("folder.stop")}>
      {t("folder.stop")}
    </Button>
  );
}

/**
 * Says that rows are missing. Below the list and not above it: the rows stay under the pointer
 * when it appears, and it can be seen from every position.
 */
function Interrupted({ code, osCode }: ProblemProps) {
  const { t } = useText();
  const box = useRef<HTMLDivElement>(null);
  useKeyboardAfterwards();
  // The row that the keyboard is at stays in view. Others stay where they are.
  useLayoutEffect(() => {
    const { keyboard, current } = useFolder.getState();
    const row = document.getElementById(`folder-row-${current}`)?.getBoundingClientRect();
    const own = box.current?.getBoundingClientRect();
    if (!keyboard || !row || !own) return;
    if (row.bottom > own.top - FADE && row.top < own.bottom) revealCurrent();
  }, []);
  const stopped = code === "cancelled";
  const known = code in problems;
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: only keeps the focus where it is
    <div ref={box} className={css.interrupted} onMouseDown={keepFocus}>
      <Banner
        alert
        tone={stopped ? "neutral" : "warning"}
        icon={problems[code] ?? WarningCircle}
        title={t(known ? `folder.${code}` : "folder.interrupted")}
        actions={
          <Button
            variant="primary"
            icon={ArrowClockwise}
            onClick={() => runCommand("folder.refresh")}
          >
            {t(stopped ? "folder.readAgain" : "folder.retry")}
          </Button>
        }
      >
        {!known && (
          <span className={css.reason}>
            {t(`error.${code}`)}
            <ErrorCodeNote osCode={osCode} />
          </span>
        )}
        {t("folder.interruptedHint")}
      </Banner>
    </div>
  );
}

function Empty() {
  const { t } = useText();
  useKeyboardOnButton();
  return (
    <EmptyState
      art={<FolderArt />}
      title={t("folder.empty")}
      actions={
        <Button data-page-focus icon={ArrowClockwise} onClick={() => runCommand("folder.refresh")}>
          {t("folder.command.refresh")}
        </Button>
      }
    >
      {t("folder.emptyHint")}
    </EmptyState>
  );
}

const problems: Record<string, Icon> = {
  accessDenied: LockKey,
  cancelled: StopCircle,
  notFound: FolderDashed,
  offline: WifiSlash,
};

interface ProblemProps {
  code: string;
  osCode?: number | undefined;
}

/** For those who look the error up. */
function ErrorCodeNote({ osCode }: { osCode?: number | undefined }) {
  const { t } = useText();
  if (osCode === undefined) return null;
  const code = `0x${osCode.toString(16).toUpperCase().padStart(8, "0")}`;
  return <span>{t("folder.errorCode", { code })}</span>;
}

function Problem({ code, osCode, path }: ProblemProps & { path: string }) {
  const { t } = useText();
  useKeyboardOnButton();
  const known = code in problems;
  // Trying again rarely finds a folder that is gone, but its parent may show where it went.
  const parentFirst = code === "notFound" && parentOf(path) !== null;
  const actions = [
    <Button
      key="retry"
      variant={parentFirst ? "secondary" : "primary"}
      data-page-focus={!parentFirst || undefined}
      icon={ArrowClockwise}
      onClick={() => runCommand("folder.refresh")}
    >
      {t(code === "cancelled" ? "folder.readAgain" : "folder.retry")}
    </Button>,
    parentOf(path) !== null && (
      <Button
        key="up"
        variant={parentFirst ? "primary" : "secondary"}
        data-page-focus={parentFirst || undefined}
        icon={ArrowUp}
        onClick={() => runCommand("folder.up")}
      >
        {t("folder.command.up")}
      </Button>
    ),
  ];
  return (
    <EmptyState
      alert
      icon={problems[code] ?? WarningCircle}
      title={t(known ? `folder.${code}` : "folder.failed")}
      actions={parentFirst ? actions.toReversed() : actions}
      note={osCode !== undefined && <ErrorCodeNote osCode={osCode} />}
    >
      {t(known ? `folder.${code}Hint` : `error.${code}`)}
    </EmptyState>
  );
}

/** Outlines of rows while the first ones are on their way. */
function Placeholder() {
  return (
    <div aria-hidden="true" className={css.placeholder}>
      {/* The place of the column headings, so that nothing moves when the rows appear. */}
      <div className={css.columns} />
      {[210, 164, 238, 142, 196, 176, 220].map((width, i) => (
        <div key={width} className={css.row} style={{ opacity: 1 - i * 0.12 }}>
          <span className={css.name}>
            <span className={css.block} style={{ width: 24, height: 24 }} />
            <span className={css.block} style={{ width }} />
          </span>
          <span className={css.modified}>
            <span className={css.block} style={{ width: 64 }} />
          </span>
          <span className={css.size}>
            <span className={css.block} style={{ width: 48 }} />
          </span>
        </div>
      ))}
    </div>
  );
}

/**
 * One character from each of the eight font files with the most common Chinese characters.
 * Loaded ahead, or the first folder with such names would wait for them.
 */
const COMMON_CHARACTERS = "新合计音印银屏桌";

function loadCommonCharacters() {
  if (!document.documentElement.lang.startsWith("zh")) return;
  const { fontFamily } = getComputedStyle(document.body);
  // Without them, text appears in a font of the system first.
  document.fonts.load(`1em ${fontFamily}`, COMMON_CHARACTERS).catch(() => undefined);
}

const columns = [
  { key: "name", command: "folder.sortByName", label: "folder.name" },
  { key: "modified", command: "folder.sortByModified", label: "folder.modified" },
  { key: "size", command: "folder.sortBySize", label: "folder.size" },
] as const;

interface RowsProps {
  title: string;
  scroller: RefObject<HTMLDivElement | null>;
}

function Rows({ title, scroller }: RowsProps) {
  const { t } = useText();
  const { listing, version, current, selection, reveal, view, keyboard } = useFolder();
  const grid = useRef<HTMLDivElement>(null);
  const compact = useSyncExternalStore(watchCompact, () => compactQuery.matches);
  const rowHeight = Number.parseInt(tokens.size[compact ? "row-compact" : "row"], 10);
  const id = listing?.id;

  // After the first rows are on screen, and once is enough: loaded files are kept.
  useEffect(() => {
    const idle = requestIdleCallback(loadCommonCharacters);
    return () => cancelIdleCallback(idle);
  }, []);

  // Keys work at once in a folder that was just opened, unless someone is typing or moving
  // through the sidebar with the keyboard.
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for every opened folder
  useEffect(() => {
    if (!document.activeElement?.matches(":focus-visible")) {
      grid.current?.focus({ preventScroll: true });
    }
  }, [id]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` stands for the rows
  const renderRow = useCallback(
    (index: number) => {
      const selected = (row: number) => {
        const entry = listing?.idAt(row);
        return entry !== null && entry !== undefined && selection.has(entry);
      };
      const on = selected(index);
      return (
        <Row
          index={index}
          version={version}
          current={index === current}
          selected={on}
          many={on && selection.size > 1}
          above={on && index > 0 && selected(index - 1)}
          below={on && selected(index + 1)}
        />
      );
    },
    [version, current, selection],
  );

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.target !== grid.current) return;
    if (event.key === "Enter") {
      // Only what can be seen to be chosen. A held key does not go on into the next folder.
      const id = listing?.idAt(current) ?? -1;
      if (!event.repeat && (keyboard || selection.has(id))) openRow(current);
      return;
    }
    if (event.key === " " && event.ctrlKey) {
      event.preventDefault();
      return select(current, "toggle", true);
    }
    const page = Math.floor((scroller.current?.clientHeight ?? 0) / rowHeight) - 1;
    // The first arrow key selects the item that the keyboard is at.
    const step = selection.size === 0 && !event.ctrlKey && !event.shiftKey ? 0 : 1;
    const target = {
      ArrowDown: current + step,
      ArrowUp: current - step,
      PageDown: current + page,
      PageUp: current - page,
      Home: 0,
      End: Number.MAX_SAFE_INTEGER,
    }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    select(target, event.shiftKey ? "range" : event.ctrlKey ? "none" : "only", true);
  };

  if (!listing) return null;
  return (
    <div
      ref={grid}
      role="grid"
      aria-label={title}
      aria-rowcount={listing.rows}
      aria-multiselectable="true"
      aria-activedescendant={`folder-row-${current}`}
      tabIndex={0}
      className={css.grid}
      data-page-focus
      data-keyboard={keyboard || undefined}
      onKeyDown={onKeyDown}
    >
      <div role="row" className={css.columns}>
        {columns.map(({ key, command, label }) => {
          const sorted = view.sort === key;
          return (
            <span
              key={key}
              role="columnheader"
              className={css[key]}
              aria-sort={sorted ? (view.descending ? "descending" : "ascending") : undefined}
            >
              <button type="button" onClick={() => runCommand(command)}>
                {t(label)}
                <ArrowDown
                  className={css.direction}
                  data-up={!(sorted ? view.descending : descendingNext(view, key)) || undefined}
                  data-shown={sorted || undefined}
                  size={12}
                  weight="bold"
                  aria-hidden
                />
              </button>
            </span>
          );
        })}
      </div>
      <VirtualRows
        key={id}
        count={listing.rows}
        rowHeight={rowHeight}
        renderRow={renderRow}
        reveal={reveal}
      />
    </div>
  );
}

interface RowProps {
  index: number;
  /** Drawn again when it changes; the row reads its data itself. */
  version: number;
  current: boolean;
  selected: boolean;
  /** One of several selected rows, and whether it touches the next ones. */
  many: boolean;
  above: boolean;
  below: boolean;
}

const howOf = (event: MouseEvent): SelectHow =>
  event.shiftKey ? "range" : event.ctrlKey ? "toggle" : "only";

const Row = memo(function Row({ index, current, selected, many, above, below }: RowProps) {
  const text = useText();
  const entry = useFolder.getState().listing?.entryAt(index);
  if (!entry) return null;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the grid handles keys
    <div
      id={`folder-row-${index}`}
      role="row"
      aria-rowindex={index + 1}
      aria-selected={selected}
      data-current={current || undefined}
      data-many={many || undefined}
      data-above={above || undefined}
      data-below={below || undefined}
      className={css.row}
      onMouseDown={(event) => {
        // A press on something selected may start to drag all of it; `click` decides.
        if (event.button === 0 && (!selected || howOf(event) !== "only"))
          select(index, howOf(event));
      }}
      onClick={(event) => {
        if (selected && howOf(event) === "only") select(index);
      }}
      onDoubleClick={() => openRow(index)}
    >
      <span role="gridcell" className={css.name}>
        <FileGlyph kind={entry.kind} size={24} />
        <FileName name={entry.name} extension={entry.extension} />
      </span>
      <span role="gridcell" className={css.modified}>
        {entry.modifiedMs !== null && formatDate(new Date(entry.modifiedMs), text)}
      </span>
      <span role="gridcell" className={css.size}>
        {entry.size !== null && text.bytes(entry.size)}
      </span>
    </div>
  );
});
