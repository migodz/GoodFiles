import type { RecentItem } from "@goodfiles/contracts";
import { FileGlyph, FileName, Menu, tip, VirtualRows } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { CaretDown, FileDashed, X } from "@phosphor-icons/react";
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
import { commandEntry, tidyEntries } from "../../core/command-items";
import { useText } from "../../core/environment";
import { usesKeyboard } from "../../core/focus";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { fullDate } from "../command-bar/place-text";
import { details, visuals } from "../home/answers";
import { dayNumber } from "../home/dates";
import { FolderTile } from "../home/folder-tile";
import { isMissing, itemEntries } from "../home/item-menu";
import { useAnswer } from "../home/lookup";
import { openInNewTab, openItems } from "../home/open";
import { foldersAbove, nameParts } from "../home/paths";
import { Picture } from "../home/picture";
import { type Group, groupKey, keyOf } from "./groups";
import css from "./list.module.css";
import {
  clearSelection,
  currentLine,
  type SelectHow,
  select,
  selectedItems,
  selectGroup,
  setKeyboard,
  toggleGroup,
  useRecent,
} from "./store";

const compactQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compactQuery.addEventListener("change", changed);
  return () => compactQuery.removeEventListener("change", changed);
};

/** So far outside the visible part, the rows of a group are not drawn. */
const NEAR = 1000;
const THUMBNAIL = 22;

const idOf = (key: string) => `recent-${key}`;
const howOf = (event: MouseEvent): SelectHow =>
  event.shiftKey ? (event.ctrlKey ? "addRange" : "range") : event.ctrlKey ? "toggle" : "only";
const keyAt = (event: MouseEvent) =>
  (event.target as Element).closest<HTMLElement>("[data-key]")?.dataset.key ?? null;

/** Opens what is selected, or shows what can be done when that is a file that is gone. */
function open(showMenu: () => void): void {
  const items = selectedItems();
  const there = items.filter((item) => !isMissing(item));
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
  const { view, current, selection, keyboard, reveal } = useRecent();
  const compact = useSyncExternalStore(watchCompact, () => compactQuery.matches);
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

  const isMany = selection.size > 1;
  return (
    <div
      ref={grid}
      role="grid"
      aria-label={t("recent.title")}
      aria-rowcount={view.lines.length - Math.max(view.folders.length - 1, 0) + 1}
      aria-multiselectable="true"
      aria-activedescendant={here && idOf(here)}
      tabIndex={0}
      className={css.grid}
      data-page-focus
      data-keyboard={keyboard || undefined}
      onKeyDown={onKeyDown}
      onFocus={() => usesKeyboard() && setKeyboard(true)}
      onMouseDown={onMouseDown}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onAuxClick={onAuxClick}
      onContextMenu={onContextMenu}
    >
      {view.folders.length > 0 && (
        <div role="row" className={css.folders}>
          {view.folders.map((item) => {
            const key = keyOf(item);
            return (
              <div
                key={key}
                id={idOf(key)}
                data-key={key}
                role="gridcell"
                aria-selected={selection.has(key)}
                data-current={key === here || undefined}
                className={css.folder}
              >
                <FolderTile path={item.path} width={(width + 16) / 4 - 16} low={compact} />
              </div>
            );
          })}
        </div>
      )}
      {view.files > 0 && (
        <div role="row" className={css.columns}>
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
          here={here}
          selection={selection}
          many={isMany}
        />
      ))}
      {menu && (
        <Menu
          label={t("recent.title")}
          anchor={menu}
          entries={tidyEntries([
            ...itemEntries(selectedItems(), t),
            "divider",
            commandEntry("recent.forget", t, { label: t("recent.remove"), icon: X }),
          ])}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}

interface GroupProps {
  group: Group;
  rowHeight: number;
  here: string | undefined;
  selection: ReadonlySet<string>;
  /** Several items are selected. */
  many: boolean;
}

function GroupPart({ group, rowHeight, here, selection, many }: GroupProps) {
  const { t, number } = useText();
  const { id, items, open } = group;
  const key = groupKey(id);
  const rows = useRef<HTMLDivElement>(null);
  const near = useNear(rows);
  const renderRow = useCallback(
    (index: number) => {
      const item = items[index];
      if (!item) return null;
      const isOn = (at: number) => {
        const other = items[at];
        return other !== undefined && selection.has(keyOf(other));
      };
      const on = isOn(index);
      return (
        <Row
          key={item.path}
          item={item}
          current={keyOf(item) === here}
          selected={on}
          many={on && many}
          above={on && isOn(index - 1)}
          below={on && isOn(index + 1)}
        />
      );
    },
    [items, selection, here, many],
  );
  return (
    <div role="rowgroup" aria-label={t(`recent.${id}`)}>
      <div
        id={idOf(key)}
        data-key={key}
        role="row"
        aria-expanded={open}
        data-current={key === here || undefined}
        className={css.heading}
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
          {near && <VirtualRows count={items.length} rowHeight={rowHeight} renderRow={renderRow} />}
        </div>
      )}
    </div>
  );
}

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
  current: boolean;
  selected: boolean;
  /** One of several selected rows, and whether it touches the next ones. */
  many: boolean;
  above: boolean;
  below: boolean;
}

const Row = memo(function Row({ item, current, selected, many, above, below }: RowProps) {
  const text = useText();
  const { t, time, day } = text;
  const { path, kind, openedMs } = item;
  const state = useAnswer(details, path)?.state;
  const missing = state === "missing";
  const key = keyOf(item);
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
      aria-selected={selected}
      data-current={current || undefined}
      data-many={many || undefined}
      data-above={above || undefined}
      data-below={below || undefined}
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
