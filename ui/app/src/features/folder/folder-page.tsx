import { Banner, Button, EmptyState, FolderArt, ProgressBar, ScrollArea } from "@goodfiles/kit";
import {
  ArrowClockwise,
  ArrowUp,
  FolderDashed,
  type Icon,
  LockKey,
  StopCircle,
  WarningCircle,
  WifiSlash,
} from "@phosphor-icons/react";
import { type MouseEvent, useEffect, useLayoutEffect, useRef } from "react";
import { CommandButton } from "../../core/command-items";
import { runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { keepFocus as keepKeyboard, usesKeyboard } from "../../core/focus";
import { useLocationName } from "../../core/locations";
import type { Place } from "../../core/navigation";
import css from "./folder-page.module.css";
import { isItem, itemId } from "./items";
import { ListPlaceholder } from "./list-view";
import { breadcrumbsOf } from "./path";
import { PathBar } from "./path-bar";
import {
  chosePosition,
  clearSelection,
  closeFolder,
  isReading,
  leaveFolder,
  openFolder,
  parentOf,
  revealCurrent,
  useFolder,
} from "./store";
import { ViewBar } from "./view-bar";
import { useFolderView } from "./views";

/** Height in which the rows fade out above the banner. */
const FADE = 16;

export function FolderPage({ place }: { place: Extract<Place, { kind: "folder" }> }) {
  const { t, number } = useText();
  const folder = useFolder();
  const { path, opened, listing, error, selection } = folder;
  const View = useFolderView()?.component;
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
        <CommandButton command="frame.back" />
        <CommandButton command="frame.forward" />
        <CommandButton command="folder.refresh" />
        <PathBar crumbs={crumbs} />
      </div>
      <ScrollArea
        scroller={scroller}
        className={css.scroller}
        onReaderScroll={chosePosition}
        onMouseDown={(event) => {
          const target = event.target as Element;
          if (isItem(target)) return;
          keepFocus(event);
          if (!target.closest("button, [role='row'], [role='toolbar']")) clearSelection();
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
        {(rows > 0 || reading) && <ViewBar empty={rows === 0} />}
        {rows > 0 && View && <View title={title} scroller={scroller} />}
        {reading && rows === 0 && <ListPlaceholder />}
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
  if (
    !list ||
    (!list.matches("[role='grid'], [role='listbox']") && document.activeElement !== list)
  )
    return;
  event.preventDefault();
  list.focus({ preventScroll: true });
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
    const row = document.getElementById(itemId(current))?.getBoundingClientRect();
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
