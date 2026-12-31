import { FileGlyph, FileName, Menu, tip } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { CheckCircle, Tag as TagIcon } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  memo,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { commandEntry } from "../../../core/command-items";
import { useText } from "../../../core/environment";
import { useLocations } from "../../../core/locations";
import { navigate } from "../../../core/navigation";
import { showError } from "../../../core/notice";
import { now } from "../../../core/params";
import { extensionStart } from "../../operations/names";
import { PathText, useFolderLabel, useListDate } from "../../operations/path-text";
import { parentPath, pathSteps } from "../../operations/paths";
import { Paper, Picture, type Pictured } from "../../operations/pictures";
import { TagPicker } from "../tag-picker";
import css from "./item-grid.module.css";
import {
  below,
  type Group,
  type Line,
  leftOf,
  lineOf,
  linesOf,
  type TagItem,
  type TagView,
  tilesFor,
  widthOf,
} from "./layout";
import { Lines } from "./lines";
import { selectedItems, useTagItems } from "./state";
import {
  changeView,
  clearSelection,
  openSelected,
  type SelectHow,
  select,
  selectAll,
} from "./store";

const low = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchLow = (changed: () => void) => {
  low.addEventListener("change", changed);
  return () => low.removeEventListener("change", changed);
};

const picturedOf = ({ path, kind, modifiedMs }: TagItem): Pictured => ({
  item: { kind: "path", path },
  id: path,
  kind,
  modifiedMs: modifiedMs ?? 0,
});

export function ItemGrid({ scroller }: { scroller: RefObject<HTMLDivElement | null> }) {
  const { t } = useText();
  const { groups, items, view, selection, current } = useTagItems();
  const grid = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(0);
  const [keyboard, setKeyboard] = useState(false);
  const [reveal, setReveal] = useState<{ line: number } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; byKey: boolean } | null>(null);
  const isLow = useSyncExternalStore(watchLow, () => low.matches);
  const gallery = view.mode === "gallery";

  useLayoutEffect(() => {
    const element = grid.current;
    if (!element) return;
    setRoom(element.clientWidth);
    const observer = new ResizeObserver(() => setRoom(element.clientWidth));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (!document.activeElement?.matches(":focus-visible")) {
      grid.current?.focus({ preventScroll: true });
    }
  }, []);

  const tiles = useMemo(() => tilesFor(room, view.size, isLow), [room, view.size, isLow]);
  const lines = useMemo(() => {
    const row = Number.parseInt(tokens.size[isLow ? "row-compact" : "row"], 10);
    const list = { columns: 1, item: row, head: 28, gap: 0, groupGap: 14 };
    return linesOf(groups, gallery ? tiles : list);
  }, [groups, gallery, tiles, isLow]);

  useEffect(() => {
    const view = scroller.current;
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey || !gallery) return;
      event.preventDefault();
      resize(event.deltaY < 0 ? 1 : -1);
    };
    view?.addEventListener("wheel", onWheel, { passive: false });
    return () => view?.removeEventListener("wheel", onWheel);
  }, [scroller, gallery]);

  const move = (event: KeyboardEvent, target: number) => {
    event.preventDefault();
    setKeyboard(true);
    select(target, event.shiftKey ? "range" : event.ctrlKey ? "none" : "only");
    setReveal({ line: lineOf(lines, useTagItems.getState().current) });
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.target !== grid.current) return;
    const act = (action: () => void) => {
      event.preventDefault();
      setKeyboard(true);
      action();
    };
    if (event.ctrlKey) {
      if (event.key === "a") return act(selectAll);
      if (event.key === " ") return act(() => select(current, "toggle"));
      if (gallery && (event.key === "=" || event.key === "+")) return act(() => resize(1));
      if (gallery && event.key === "-") return act(() => resize(-1));
      if (gallery && event.key === "0") return act(() => changeView({ size: 2 }));
    }
    const height = (scroller.current?.clientHeight ?? 0) - 96;
    const page = Math.max(1, Math.floor(height / ((lines[0]?.height ?? 0) || 1)));
    const down = (by: number) => {
      const line = Math.max(0, Math.min(lineOf(lines, current) + by, lines.length - 1));
      return below(lines, current, line - lineOf(lines, current));
    };
    // The first arrow key selects the item that the keyboard is at.
    const step = selection.size === 0 && !event.ctrlKey && !event.shiftKey ? 0 : 1;
    switch (event.key) {
      case "ArrowDown":
        return move(event, step ? down(1) : current);
      case "ArrowUp":
        return move(event, step ? down(-1) : current);
      case "ArrowRight":
        return gallery ? move(event, current + step) : undefined;
      case "ArrowLeft":
        return gallery ? move(event, current - step) : undefined;
      case "PageDown":
        return move(event, down(page));
      case "PageUp":
        return move(event, down(-page));
      case "Home":
        return move(event, 0);
      case "End":
        return move(event, items.length - 1);
      case "Escape":
        return selection.size > 0 ? act(clearSelection) : undefined;
      case "Enter":
        return act(
          () => !event.repeat && void openSelected({ items: selectedItems() }).catch(showError),
        );
    }
  };
  const onContextMenu = (event: MouseEvent) => {
    event.preventDefault();
    if (event.button === 2) {
      if (!(event.target as Element).closest("[data-item]")) return;
      return setMenu({ x: event.clientX, y: event.clientY, byKey: false });
    }
    // From the keyboard, the event has no place of its own.
    if (selection.size === 0) select(current, "only");
    const box = document.getElementById(`tagged-${current}`)?.getBoundingClientRect();
    if (box) setMenu({ x: box.left + 24, y: box.bottom - 8, byKey: true });
  };

  const drawn = (line: Line) => (
    <>
      {line.heads.map(({ group, column, span }) => (
        <Heading
          key={group.folder}
          group={group}
          left={gallery ? leftOf(column, tiles.width) : 0}
          width={gallery ? widthOf(span, tiles.width) : room}
        />
      ))}
      {line.items.map(({ index, column }) => {
        const item = items[index];
        if (!item) return null;
        const props = {
          index,
          item,
          selected: selection.has(item.path),
          many: selection.size > 1,
          current: index === current,
        };
        return gallery ? (
          <Tile
            key={index}
            {...props}
            left={leftOf(column, tiles.width)}
            width={tiles.width}
            ground={tiles.ground}
          />
        ) : (
          <Row key={index} {...props} />
        );
      })}
    </>
  );
  return (
    <div
      ref={grid}
      role="listbox"
      aria-label={t("tags.itemList")}
      aria-multiselectable
      aria-activedescendant={`tagged-${current}`}
      tabIndex={0}
      className={css.grid}
      data-page-focus
      data-keyboard={keyboard || undefined}
      onKeyDown={onKeyDown}
      onMouseDown={(event) => {
        setKeyboard(false);
        const target = event.target as Element;
        if (event.button === 0 && !target.closest("[data-item], button, [popover]")) {
          clearSelection();
        }
      }}
      onContextMenu={onContextMenu}
    >
      {!gallery && <Columns view={view} />}
      {room > 0 && (
        <Lines lines={lines} scroller={scroller} reveal={reveal}>
          {drawn}
        </Lines>
      )}
      {menu && <ItemMenu key={`${menu.x},${menu.y}`} at={menu} onClose={() => setMenu(null)} />}
    </div>
  );
}

function resize(by: number): void {
  const { view } = useTagItems.getState();
  const size = Math.max(0, Math.min(view.size + by, 4));
  if (size !== view.size) changeView({ size });
}

function ItemMenu(props: { at: { x: number; y: number; byKey: boolean }; onClose: () => void }) {
  const { at, onClose } = props;
  const { t } = useText();
  const [items] = useState(selectedItems);
  const [paths] = useState(() => items.map(({ path }) => path));
  const [first] = items;
  return (
    <Menu
      label={paths.length === 1 && first ? first.name : t("tags.selected", { count: paths.length })}
      anchor={at}
      start={at.byKey ? "first" : undefined}
      entries={[
        commandEntry("tags.openItem", t, { shortcut: "Enter" }),
        commandEntry("tags.openLocation", t),
        "divider",
        commandEntry("tags.copy", t, { shortcut: "Ctrl+C" }),
        commandEntry("tags.copyPath", t),
        "divider",
        {
          id: "tags",
          label: t("tags.tags"),
          icon: TagIcon,
          panel: (panel) => <TagPicker paths={paths} {...panel} />,
        },
        commandEntry("tags.removeThis", t),
      ]}
      onClose={onClose}
    />
  );
}

function Heading({ group, left, width }: { group: Group; left: number; width: number }) {
  const { number } = useText();
  const { folder, items } = group;
  const label = useFolderLabel(folder);
  const locations = useLocations((state) => state.items);
  const above = parentPath(folder);
  const steps = above === folder ? [] : pathSteps(above, locations);
  const away = items.every(({ state }) => state === "offline");
  return (
    <div className={css.heading} data-away={away || undefined} style={{ left, width }}>
      <FileGlyph kind="folder" size={20} />
      <button
        type="button"
        tabIndex={-1}
        {...tip(folder)}
        onClick={() => navigate.to({ kind: "folder", path: folder })}
      >
        {label}
      </button>
      <span className={css.number}>{number(items.length)}</span>
      <span className={css.above}>{(steps.length > 1 ? steps.slice(1) : steps).join(" / ")}</span>
    </div>
  );
}

interface ItemProps {
  index: number;
  item: TagItem;
  selected: boolean;
  /** Whether several are selected. */
  many: boolean;
  current: boolean;
}

const howOf = (event: MouseEvent): SelectHow =>
  event.shiftKey ? (event.ctrlKey ? "add" : "range") : event.ctrlKey ? "toggle" : "only";

const handlers = ({ index, item, selected, current }: ItemProps) => ({
  id: `tagged-${index}`,
  "data-item": true,
  "data-current": current || undefined,
  "data-away": item.state !== "present" || undefined,
  onMouseDown: (event: MouseEvent) => {
    // A press on something selected may be for all of it; `click` decides.
    if (event.button === 0 && (!selected || howOf(event) !== "only")) select(index, howOf(event));
    if (event.button === 2 && !selected) select(index, "only");
  },
  onClick: (event: MouseEvent) => {
    if (selected && howOf(event) === "only") select(index, "only");
  },
  onDoubleClick: () => void openSelected({ items: selectedItems() }).catch(showError),
});

const nameOf = ({ name, kind }: TagItem) => (
  <FileName name={name} extension={name.slice(extensionStart(name, kind === "folder"))} />
);

/** Their first page is read from the top. The others are seen as a whole. */
const PAGES = new Set(["document", "text", "code"]);

interface TileProps extends ItemProps {
  left: number;
  width: number;
  ground: number;
}

const Tile = memo(function Tile(props: TileProps) {
  const { item, selected, many, left, width, ground } = props;
  const { bytes } = useText();
  const page = PAGES.has(item.kind);
  return (
    <div
      {...handlers(props)}
      role="option"
      aria-selected={selected}
      className={css.tile}
      style={{ left, width }}
    >
      <span className={css.ground} data-page={page || undefined} style={{ height: ground }}>
        <Paper
          of={picturedOf(item)}
          width={Math.round(page ? width * 0.667 : width - 36)}
          height={page ? 2000 : ground - 26}
          glyph={48}
        />
        {selected && many && (
          <CheckCircle className={css.check} size={20} weight="fill" aria-hidden />
        )}
      </span>
      <span className={css.caption}>
        {nameOf(item)}
        <span className={css.number}>{item.size !== null && bytes(item.size)}</span>
      </span>
    </div>
  );
});

const Row = memo(function Row(props: ItemProps) {
  const { item, selected, many } = props;
  const { bytes } = useText();
  const date = useListDate();
  return (
    <div
      {...handlers(props)}
      role="option"
      aria-selected={selected}
      data-many={(selected && many) || undefined}
      className={css.row}
    >
      <span className={css.name}>
        {item.kind === "image" || item.kind === "video" ? (
          <Picture of={picturedOf(item)} width={24} height={24} glyph={24} />
        ) : (
          <FileGlyph kind={item.kind} size={24} />
        )}
        {nameOf(item)}
      </span>
      <span className={css.place}>
        <PathText path={item.folder} short />
      </span>
      <span className={css.date}>{item.modifiedMs !== null && date(item.modifiedMs, now())}</span>
      <span className={css.size}>{item.size !== null && bytes(item.size)}</span>
    </div>
  );
});

const COLUMNS = [
  { sort: "name", label: "tags.name", name: css.name },
  { sort: null, label: "tags.location", name: css.place },
  { sort: "modified", label: "tags.modified", name: css.date },
  { sort: "size", label: "tags.size", name: css.size },
] as const;

function Columns({ view }: { view: TagView }) {
  const { t } = useText();
  return (
    <div role="presentation" className={css.columns}>
      {COLUMNS.map(({ sort, label, name }) => (
        <span key={label} className={name}>
          {sort ? (
            <button
              type="button"
              tabIndex={-1}
              data-sorted={view.sort === sort || undefined}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => sortBy(sort)}
            >
              {t(label)}
              {view.sort === sort && <span aria-hidden>{view.descending ? " ↓" : " ↑"}</span>}
            </button>
          ) : (
            t(label)
          )}
        </span>
      ))}
    </div>
  );
}

/** The same one again turns the order around. */
export function sortBy(sort: TagView["sort"]): void {
  const { view } = useTagItems.getState();
  changeView({ sort, descending: view.sort === sort ? !view.descending : sort !== "name" });
}
