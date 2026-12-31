import type { RecentItem } from "@goodfiles/contracts";
import { FileGlyph, FileName, tip, VirtualRows } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { CaretDown, FileDashed } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  memo,
  type RefObject,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { flushSync } from "react-dom";
import { useText } from "../../core/environment";
import { usesKeyboard } from "../../core/focus";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { fullDate } from "../command-bar/place-text";
import { details, isMissing, visuals } from "../home/answers";
import { dayNumber } from "../home/dates";
import { FolderOutline, FolderTile } from "../home/folder-tile";
import { lazyPart } from "../home/lazy-part";
import { useAnswer } from "../home/lookup";
import { openInNewTab, openItems } from "../home/open";
import { Block } from "../home/outlines";
import { foldersAbove, nameParts } from "../home/paths";
import { Picture } from "../home/picture";
import { type Group, type GroupId, groupKey, keyOf } from "./groups";
import css from "./list.module.css";
import { clearSelection, currentLine, type RecentState, selectedItems, useRecent } from "./state";
import { type SelectHow, select, selectGroup, setKeyboard, toggleGroup } from "./store";

export const recentMenu = lazyPart(async () => (await import("./menu")).RecentMenu);

const compactQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compactQuery.addEventListener("change", changed);
  return () => compactQuery.removeEventListener("change", changed);
};

/** Whether the window is so low that rows and folders are too. */
export const useCompact = (): boolean =>
  useSyncExternalStore(watchCompact, () => compactQuery.matches);

/** So far outside the visible part, the rows of a group are not drawn. */
const NEAR = 1000;
const THUMBNAIL = 22;

const idOf = (key: string) => `recent-${key}`;
const howOf = (event: MouseEvent): SelectHow =>
  event.shiftKey ? (event.ctrlKey ? "addRange" : "range") : event.ctrlKey ? "toggle" : "only";
const keyAt = (event: MouseEvent) =>
  (event.target as Element).closest<HTMLElement>("[data-key]")?.dataset.key ?? null;

/** Cards of folders do not grow beyond this in a wide window. */
const WIDEST = 264;
const GAP = 16;

const isCurrent = ({ current, view }: RecentState, key: string) =>
  key === (current ?? view.lines[0]?.key);

/** Opens what is selected, or shows what can be done when that is a file that is gone. */
function open(showMenu: () => void): void {
  const items = selectedItems();
  const there = items.filter(({ path }) => !isMissing(path));
  if (there.length > 0) openItems(there).catch(showError);
  else if (items.length > 0) showMenu();
}

export function List({
  scroller,
  width,
}: {
  scroller: RefObject<HTMLElement | null>;
  width: number;
}) {
  const { t } = useText();
  const { files, view, current, selection, keyboard, reveal } = useRecent();
  const compact = useCompact();
  const rowHeight = Number.parseInt(tokens.size[compact ? "row-compact" : "row"], 10);
  const grid = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const here = current ?? view.lines[0]?.key;

  // Keys work at once, unless someone is typing or moving through the sidebar with them.
  useLayoutEffect(() => {
    if (!document.activeElement?.matches(":focus-visible")) {
      grid.current?.focus({ preventScroll: true });
    }
  }, []);

  /** Position of a line in the window, also when it is not drawn. */
  const boxOf = (key: string) => {
    const line = view.lines[view.at.get(key) ?? -1];
    if (!line?.item || !line.group) {
      const box = document.getElementById(idOf(key))?.getBoundingClientRect();
      return box && { left: box.left, top: box.top, height: box.height };
    }
    const rows = document.getElementById(`recent-rows-${line.group}`)?.getBoundingClientRect();
    const first = view.at.get(groupKey(line.group)) ?? 0;
    const row = (view.at.get(key) ?? 0) - first - 1;
    return rows && { left: rows.left, top: rows.top + row * rowHeight, height: rowHeight };
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for every wish to see the line
  useLayoutEffect(() => {
    const [scroll, box] = [scroller.current, here && boxOf(here)];
    if (!reveal || !scroll || !box || !here) return;
    const first = view.groups[0];
    // The first lines also show what stands above them.
    if (!view.lines[view.at.get(here) ?? 0]?.group || (first && here === groupKey(first.id))) {
      scroll.scrollTop = 0;
      return;
    }
    const area = scroll.getBoundingClientRect();
    // The headings that stay at the top, the last of them only above rows.
    const covered = Number.parseFloat(getComputedStyle(scroll).getPropertyValue("--covered-top"));
    const from = area.top + covered - (here.startsWith("group:") ? box.height : 0);
    if (box.top < from) scroll.scrollTop -= from - box.top;
    else if (box.top + box.height > area.bottom) {
      scroll.scrollTop += box.top + box.height - area.bottom;
    }
  }, [reveal]);

  const openMenu = (point?: { x: number; y: number }) => {
    const box = here && boxOf(currentLine()?.key ?? here);
    setMenu(point ?? (box ? { x: box.left + 36, y: box.top + box.height } : null));
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.metaKey || event.target !== grid.current) return;
    const line = currentLine();
    if (!line) return;
    const { key, item, group } = line;
    const at = view.at.get(key) ?? 0;
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.repeat) return;
      if (event.ctrlKey && event.shiftKey) {
        // Each one opens beside the tab on screen, so the last one comes first.
        for (const each of selectedItems().toReversed()) if (each.folder) openInNewTab(each.path);
        return;
      }
      if (!item && group) toggleGroup(group);
      else if (selection.size > 0) open(openMenu);
      else if (keyboard) {
        select(key);
        open(openMenu);
      }
      return;
    }
    if (event.key === " ") {
      event.preventDefault();
      if (!item && group) selectGroup(group);
      else if (event.ctrlKey) select(key, "toggle");
      return setKeyboard(true);
    }
    const { length } = view.lines;
    const folders = view.folders.length;
    const page = Math.max(Math.floor((scroller.current?.clientHeight ?? 0) / rowHeight) - 3, 1);
    // The first arrow key selects the item that the keyboard is at.
    const stays = selection.size === 0 && !keyboard && item && !event.ctrlKey && !event.shiftKey;
    const step = stays ? 0 : 1;
    const isCard = at < folders;
    let target: number | undefined;
    switch (event.key) {
      case "ArrowDown":
        target = isCard && step > 0 ? folders : at + step;
        break;
      case "ArrowUp":
        // The cards stand beside each other, so nothing is above them.
        target = isCard ? at : at === folders ? 0 : at - step;
        break;
      case "ArrowLeft":
      case "ArrowRight": {
        const by = event.key === "ArrowLeft" ? -step : step;
        if (isCard) target = Math.min(Math.max(at + by, 0), folders - 1);
        else if (!item && group) toggleGroup(group, by >= 0);
        else if (group && event.key === "ArrowLeft") target = view.at.get(groupKey(group));
        break;
      }
      case "PageDown":
        target = at + page;
        break;
      case "PageUp":
        target = at - page;
        break;
      case "Home":
        target = 0;
        break;
      case "End":
        target = length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    setKeyboard(true);
    if (target === undefined) return;
    const next = view.lines[Math.min(Math.max(target, 0), length - 1)];
    if (next) select(next.key, event.shiftKey ? "range" : event.ctrlKey ? "none" : "only", true);
  };

  const onMouseDown = (event: MouseEvent) => {
    setKeyboard(false);
    const key = keyAt(event);
    if (key === null) return;
    const chosen = selection.has(key);
    if (event.button === 1) event.preventDefault();
    else if (event.button === 2) {
      if (!chosen && !key.startsWith("group:")) select(key);
      // A press on something selected may start to drag all of it; `click` decides.
    } else if (!key.startsWith("group:") && (!chosen || howOf(event) !== "only")) {
      select(key, howOf(event));
    }
  };
  const onClick = (event: MouseEvent) => {
    const key = keyAt(event);
    const group = view.groups.find(({ id }) => groupKey(id) === key);
    if (group && key) {
      select(key, "none");
      toggleGroup(group.id);
    } else if (key && selection.has(key) && howOf(event) === "only") select(key);
  };
  const folderAt = (event: MouseEvent) => {
    const line = view.lines[view.at.get(keyAt(event) ?? "") ?? -1];
    return line?.item?.folder ? line.item.path : null;
  };
  const onDoubleClick = (event: MouseEvent) => {
    const folder = folderAt(event);
    if (!keyAt(event)?.startsWith("item:")) return;
    if (event.ctrlKey && folder) openInNewTab(folder);
    else if (!event.ctrlKey && !event.shiftKey) open(openMenu);
  };
  const onAuxClick = (event: MouseEvent) => {
    const folder = event.button === 1 ? folderAt(event) : null;
    if (folder) openInNewTab(folder);
  };
  const onContextMenu = (event: MouseEvent) => {
    event.preventDefault();
    const byKey = usesKeyboard();
    if (!byKey && !keyAt(event)?.startsWith("item:")) return;
    if (useRecent.getState().selection.size === 0) {
      const line = currentLine();
      if (!line?.item) return;
      select(line.key);
    }
    openMenu(byKey ? undefined : { x: event.clientX, y: event.clientY });
  };

  const folderRows = view.folders.length > 0 ? 1 : 0;
  const headRows = folderRows + (view.files > 0 ? 1 : 0);
  /** Which row of the grid a line stands in. */
  const rowOf = (key: string) => headRows + (view.at.get(key) ?? 0) - view.folders.length + 1;
  // The last one is the oldest. The years stay in the column when the filter hides their files.
  const year = now().getFullYear();
  const others = [files?.[0], files?.at(-1)].some(
    (item) => item && new Date(item.openedMs).getFullYear() !== year,
  );
  return (
    <div
      ref={grid}
      role="grid"
      aria-label={t("recent.title")}
      aria-rowcount={headRows + view.lines.length - view.folders.length}
      aria-multiselectable="true"
      aria-activedescendant={here && idOf(here)}
      tabIndex={0}
      className={css.grid}
      data-page-focus
      data-keyboard={keyboard || undefined}
      data-years={others || undefined}
      onKeyDown={onKeyDown}
      onFocus={() => usesKeyboard() && setKeyboard(true)}
      onMouseDown={onMouseDown}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onAuxClick={onAuxClick}
      onContextMenu={onContextMenu}
    >
      {view.folders.length > 0 && (
        <div role="row" aria-rowindex={1} className={css.folders}>
          {view.folders.map((item) => (
            <FolderCard
              key={keyOf(item)}
              path={item.path}
              line={keyOf(item)}
              width={Math.min((width + GAP) / 4 - GAP, WIDEST)}
              low={compact}
            />
          ))}
        </div>
      )}
      {view.files > 0 && (
        <div role="row" aria-rowindex={headRows} className={css.columns} data-sticky>
          <span role="columnheader" className={css.name}>
            {t("recent.filesSummary", { count: view.files })}
          </span>
          <span role="columnheader" className={css.location}>
            {t("recent.columnLocation")}
          </span>
          <span role="columnheader" className={css.time}>
            {t("recent.columnActivity")}
          </span>
        </div>
      )}
      {view.groups.map((group) => (
        <GroupPart
          key={group.id}
          group={group}
          rowHeight={rowHeight}
          row={rowOf(groupKey(group.id))}
        />
      ))}
      {menu && <recentMenu.Part anchor={menu} onClose={() => setMenu(null)} />}
    </div>
  );
}

interface CardProps {
  path: string;
  /** Its key among the lines. */
  line: string;
  width: number;
  low: boolean;
}

const FolderCard = memo(function FolderCard({ path, line, width, low }: CardProps) {
  const selected = useRecent(({ selection }) => selection.has(line));
  const current = useRecent((state) => isCurrent(state, line));
  return (
    <div
      id={idOf(line)}
      data-key={line}
      role="gridcell"
      aria-selected={selected}
      data-current={current || undefined}
      className={css.folder}
    >
      <FolderTile path={path} width={width} low={low} />
    </div>
  );
});

/** Which file of a group the keyboard is at, or -1. */
function currentIn({ current, view }: RecentState, id: GroupId): number {
  const at = view.at.get(current ?? "") ?? -1;
  const line = view.lines[at];
  return line?.item && line.group === id ? at - (view.at.get(groupKey(id)) ?? 0) - 1 : -1;
}

interface GroupProps {
  group: Group;
  rowHeight: number;
  /** Which row of the grid its heading is. */
  row: number;
}

/** What is selected changes only the rows that it is about. */
const GroupPart = memo(function GroupPart({ group, rowHeight, row }: GroupProps) {
  const { t, number } = useText();
  const { id, items, open } = group;
  const key = groupKey(id);
  const rows = useRef<HTMLDivElement>(null);
  const near = useNear(rows);
  const here = useRecent((state) => isCurrent(state, key));
  // Screen readers are told that the keyboard is there, so it is there also when out of sight.
  const kept = useRecent((state) => currentIn(state, id));
  const renderRow = useCallback(
    (index: number) => {
      const item = items[index];
      const [above, below] = [items[index - 1], items[index + 1]];
      return (
        item && (
          <Row
            key={item.path}
            item={item}
            row={row + index + 1}
            above={above && keyOf(above)}
            below={below && keyOf(below)}
          />
        )
      );
    },
    [items, row],
  );
  return (
    <div role="rowgroup" aria-label={t(`recent.${id}`)}>
      <div
        id={idOf(key)}
        data-key={key}
        role="row"
        aria-rowindex={row}
        aria-expanded={open}
        data-current={here || undefined}
        className={css.heading}
        data-sticky
      >
        <span role="gridcell">
          <CaretDown size={12} weight="bold" aria-hidden />
          <span className={css.groupName}>{t(`recent.${id}`)}</span>
          <span className={css.groupCount}>{number(items.length)}</span>
        </span>
      </div>
      {open && (
        <div
          ref={rows}
          id={`recent-rows-${id}`}
          role="presentation"
          style={{ height: items.length * rowHeight }}
        >
          {near ? (
            <VirtualRows
              count={items.length}
              rowHeight={rowHeight}
              renderRow={renderRow}
              keep={kept < 0 ? undefined : kept}
            />
          ) : (
            kept >= 0 && (
              <div role="presentation" style={{ paddingTop: kept * rowHeight }}>
                {renderRow(kept)}
              </div>
            )
          )}
        </div>
      )}
    </div>
  );
});

/** Whether an element is on screen or close to it. */
function useNear(element: RefObject<HTMLElement | null>): boolean {
  const [near, setNear] = useState(false);
  useLayoutEffect(() => {
    const view = element.current?.closest<HTMLElement>("[data-scroll-area]");
    if (!view) return;
    const look = () => {
      const box = element.current?.getBoundingClientRect();
      const area = view.getBoundingClientRect();
      if (box) setNear(box.top < area.bottom + NEAR && box.bottom > area.top - NEAR);
    };
    look();
    // Within the event, so that the rows appear together with the new position.
    const scrolled = () => flushSync(look);
    view.addEventListener("scroll", scrolled, { passive: true });
    // Its place also depends on the groups above it.
    const moved = new ResizeObserver(scrolled);
    moved.observe(view);
    const grid = element.current?.closest("[role='grid']");
    if (grid) moved.observe(grid);
    return () => {
      view.removeEventListener("scroll", scrolled);
      moved.disconnect();
    };
  }, [element]);
  return near;
}

interface RowProps {
  item: RecentItem;
  /** Which row of the grid it is. */
  row: number;
  /** Keys of the rows that it touches. */
  above: string | undefined;
  below: string | undefined;
}

const Row = memo(function Row({ item, row, above, below }: RowProps) {
  const key = keyOf(item);
  const selected = useRecent(({ selection }) => selection.has(key));
  const current = useRecent((state) => isCurrent(state, key));
  /** One of several selected rows, and whether the next ones are selected too. */
  const many = useRecent(({ selection }) => selection.size > 1 && selection.has(key));
  const isJoined = ({ selection }: RecentState, other: string | undefined) =>
    other !== undefined && selection.has(key) && selection.has(other);
  const joinsAbove = useRecent((state) => isJoined(state, above));
  const joinsBelow = useRecent((state) => isJoined(state, below));
  const text = useText();
  const { t, time, day } = text;
  const { path, kind, openedMs } = item;
  const state = useAnswer(details, path)?.state;
  const missing = state === "missing";
  const date = new Date(openedMs);
  const age = dayNumber(now()) - dayNumber(date);
  const thisYear = date.getFullYear() === now().getFullYear();
  const used =
    age === 0 || age === 1
      ? time(date)
      : thisYear
        ? t("recent.dateAt", { day: day(date), time: time(date) })
        : day(date, true);
  return (
    <div
      id={idOf(key)}
      data-key={key}
      role="row"
      aria-rowindex={row}
      aria-selected={selected}
      data-current={current || undefined}
      data-many={many || undefined}
      data-above={joinsAbove || undefined}
      data-below={joinsBelow || undefined}
      data-away={missing || state === "offline" || undefined}
      className={css.row}
    >
      <span role="gridcell" className={css.name}>
        <span className={css.icon}>
          {missing ? (
            <FileDashed size={20} aria-hidden />
          ) : kind === "image" ? (
            <Thumbnail path={path} />
          ) : (
            <FileGlyph kind={kind} size={24} />
          )}
        </span>
        <FileName {...nameParts(path, false)} />
      </span>
      <span role="gridcell" className={css.location} {...tip(path)}>
        {missing ? t("recent.missing") : foldersAbove(path).slice(-2).join(" / ")}
      </span>
      <span role="gridcell" className={css.time} {...tip(fullDate(date, text))}>
        {used}
      </span>
    </div>
  );
});

function Thumbnail({ path }: { path: string }) {
  const visual = useAnswer(visuals, path);
  const wide = visual && visual.height > 0 ? Math.max(visual.width / visual.height, 1) : 1;
  return (
    <Picture visual={visual} width={THUMBNAIL * wide} className={css.thumbnail}>
      <FileGlyph kind="image" size={24} />
    </Picture>
  );
}

/** Widths of the names, so that they look like some. */
const NAMES = [210, 164, 238, 142, 196, 176, 220];

/** Stands where the list will be, with everything in its place. */
export function Outline() {
  const low = useCompact();
  return (
    <div aria-hidden="true" className={css.outline}>
      <div className={css.folders}>
        {[1, 2, 3, 4].map((each) => (
          <div key={each} className={css.folder}>
            <FolderOutline low={low} />
          </div>
        ))}
      </div>
      <div className={css.columns}>
        <span className={css.name}>
          <Block width={56} />
        </span>
        <span className={css.location}>
          <Block width={28} />
        </span>
        <span className={css.time}>
          <Block width={48} />
        </span>
      </div>
      <div className={css.heading}>
        <span>
          <Block width={64} />
        </span>
      </div>
      {NAMES.map((width, index) => (
        <div key={width} className={css.row} style={{ opacity: 1 - index * 0.11 }}>
          <span className={css.name}>
            <Block className={css.icon} />
            <Block width={width} />
          </span>
          <span className={css.location}>
            <Block width={120} />
          </span>
          <span className={css.time}>
            <Block width={40} />
          </span>
        </div>
      ))}
    </div>
  );
}

/** Empty places of the page belong to the list too. */
export function pressBeside(event: MouseEvent): void {
  const target = event.target as Element;
  if (target.closest("[data-key], button, input")) return;
  event.preventDefault();
  setKeyboard(false);
  clearSelection();
  document.querySelector<HTMLElement>("[role='grid'][data-page-focus]")?.focus({
    preventScroll: true,
  });
}
