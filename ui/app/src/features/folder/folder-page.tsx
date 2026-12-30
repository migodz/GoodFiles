import {
  Button,
  EmptyState,
  FileGlyph,
  FileName,
  FolderArt,
  IconButton,
  ProgressLine,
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
  useState,
  useSyncExternalStore,
} from "react";
import { SlotContent } from "../../core/app";
import { runCommand, useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import type { Place } from "../../core/navigation";
import css from "./folder-page.module.css";
import { formatDate } from "./format-date";
import { breadcrumbsOf } from "./path";
import { PathBar } from "./path-bar";
import {
  clearSelection,
  closeFolder,
  leaveFolder,
  openFolder,
  openRow,
  parentOf,
  type SelectHow,
  select,
  useFolder,
} from "./store";

const compactQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compactQuery.addEventListener("change", changed);
  return () => compactQuery.removeEventListener("change", changed);
};

export function FolderPage({ place }: { place: Extract<Place, { kind: "folder" }> }) {
  const { t, number } = useText();
  const { path, opened, listing, loading, error, selection } = useFolder();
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
  const crumbs = opened?.breadcrumbs ?? breadcrumbsOf(shown);
  const title = crumbs.at(-1)?.label ?? shown;
  const rows = listing?.rows ?? 0;
  const reading = loading || listing?.complete === false;
  return (
    <div className={css.page}>
      <div className={css.toolbar}>
        <HistoryButton icon={ArrowLeft} command="back" />
        <HistoryButton icon={ArrowRight} command="forward" />
        <PathBar crumbs={crumbs} />
        <SlotContent name="toolbar" />
      </div>
      <ScrollArea
        scroller={scroller}
        className={css.scroller}
        onMouseDown={(event) => {
          if (!(event.target as Element).closest("button, [role='row']")) clearSelection();
        }}
      >
        <header className={css.head}>
          <h1 className={css.title}>{title}</h1>
          {rows > 0 && !reading && (
            <span className={css.count} role="status">
              {selection.size > 0
                ? t("folder.selected", { count: rows, selected: number(selection.size) })
                : t("folder.items", { count: rows })}
            </span>
          )}
        </header>
        {reading && (
          <div className={css.reading} role="status">
            <ProgressLine />
            {rows > 0 ? t("folder.loading", { loaded: number(rows) }) : t("folder.opening")}
          </div>
        )}
        {rows > 0 && <Rows title={title} scroller={scroller} />}
        {reading && rows === 0 && <Placeholder />}
        {error && <Problem code={error.code} osCode={error.osCode} path={shown} />}
        {listing?.complete && rows === 0 && !error && (
          <EmptyState
            art={<FolderArt />}
            title={t("folder.empty")}
            actions={
              <Button icon={ArrowClockwise} onClick={() => runCommand("folder.refresh")}>
                {t("folder.command.refresh")}
              </Button>
            }
          >
            {t("folder.emptyHint")}
          </EmptyState>
        )}
      </ScrollArea>
    </div>
  );
}

function HistoryButton({ icon, command }: { icon: Icon; command: "back" | "forward" }) {
  const { t } = useText();
  const id = `frame.${command}`;
  return (
    <IconButton
      icon={icon}
      label={t(`frame.command.${command}`)}
      disabled={!useCommandEnabled(id)}
      onClick={() => runCommand(id)}
    />
  );
}

const problems: Record<string, Icon> = {
  accessDenied: LockKey,
  notFound: FolderDashed,
  offline: WifiSlash,
};

function Problem({
  code,
  osCode,
  path,
}: {
  code: string;
  osCode?: number | undefined;
  path: string;
}) {
  const { t } = useText();
  const known = code in problems;
  return (
    <EmptyState
      alert
      icon={problems[code] ?? WarningCircle}
      title={t(known ? `folder.${code}` : "folder.failed")}
      actions={
        <>
          <Button
            variant="primary"
            icon={ArrowClockwise}
            onClick={() => runCommand("folder.refresh")}
          >
            {t("folder.retry")}
          </Button>
          {parentOf(path) !== null && (
            <Button icon={ArrowUp} onClick={() => runCommand("folder.up")}>
              {t("folder.command.up")}
            </Button>
          )}
        </>
      }
      note={
        osCode !== undefined &&
        t("folder.errorCode", { code: `0x${osCode.toString(16).toUpperCase().padStart(8, "0")}` })
      }
    >
      {t(known ? `folder.${code}Hint` : `error.${code}`)}
    </EmptyState>
  );
}

/** Outlines of rows while the first ones are on their way. */
function Placeholder() {
  return (
    <div aria-hidden="true" className={css.placeholder}>
      {[210, 164, 238, 142, 196, 176, 220].map((width, i) => (
        <div key={width} className={css.row} style={{ opacity: 1 - i * 0.12 }}>
          <span className={css.block} style={{ width: 24, height: 24 }} />
          <span className={css.block} style={{ width }} />
          <span className={css.space} />
          <span className={css.block} style={{ width: 64 }} />
          <span className={css.block} style={{ width: 48 }} />
        </div>
      ))}
    </div>
  );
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
  const { listing, version, current, selection, reveal, view } = useFolder();
  const grid = useRef<HTMLDivElement>(null);
  /** The focus is drawn only while the keyboard is in use. */
  const [byKeyboard, setByKeyboard] = useState(false);
  const compact = useSyncExternalStore(watchCompact, () => compactQuery.matches);
  const rowHeight = Number.parseInt(tokens.size[compact ? "row-compact" : "row"], 10);
  const id = listing?.id;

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
    setByKeyboard(true);
    if (event.altKey || event.target !== grid.current) return;
    if (event.key === "Enter") return openRow(current);
    if (event.key === " " && event.ctrlKey) {
      event.preventDefault();
      return select(current, "toggle");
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
    select(target, event.shiftKey ? "range" : event.ctrlKey ? "none" : "only");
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
      data-keyboard={byKeyboard || undefined}
      onKeyDown={onKeyDown}
      onPointerDown={() => setByKeyboard(false)}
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
                  data-up={!view.descending || undefined}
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
