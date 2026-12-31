import type { RecycledItem, RecycledSortKey } from "@goodfiles/contracts";
import { FileName, Menu, type Reveal, VirtualRows } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { ArrowDown } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  memo,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { commandEntry, tidyEntries } from "../../core/command-items";
import { useText } from "../../core/environment";
import { now } from "../../core/params";
import { extensionStart } from "../operations/names";
import { PathText, useListDate } from "../operations/path-text";
import { parentPath } from "../operations/paths";
import { Picture } from "../operations/pictures";
import css from "./bin-list.module.css";
import { openSelected } from "./restore";
import { selectedOf, useBin } from "./state";
import { picturedOf, type SelectHow, select, sortBy } from "./store";

const compact = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compact.addEventListener("change", changed);
  return () => compact.removeEventListener("change", changed);
};

const COLUMNS: { sort: RecycledSortKey; label: string; name: string | undefined }[] = [
  { sort: "name", label: "recycle-bin.itemsHeading", name: css.name },
  { sort: "originalPath", label: "recycle-bin.originalPath", name: css.place },
  { sort: "deleted", label: "recycle-bin.deleted", name: css.date },
  { sort: "size", label: "recycle-bin.size", name: css.size },
];

export function BinList({ scroller }: { scroller: RefObject<HTMLDivElement | null> }) {
  const { t } = useText();
  const { items, selection, current, sort, descending } = useBin();
  const grid = useRef<HTMLDivElement>(null);
  const [reveal, setReveal] = useState<Reveal | null>(null);
  /** The ring is for the keyboard only. */
  const [keyboard, setKeyboard] = useState(false);
  const [menu, setMenu] = useState<{ x: number; y: number; byKey: boolean } | null>(null);
  const rowHeight = Number.parseInt(
    tokens.size[useSyncExternalStore(watchCompact, () => compact.matches) ? "row-compact" : "row"],
    10,
  );

  // Keys work at once, unless someone moves through the sidebar with them.
  useEffect(() => {
    if (!document.activeElement?.matches(":focus-visible")) {
      grid.current?.focus({ preventScroll: true });
    }
  }, []);

  const renderRow = useCallback(
    (row: number) => {
      const item = items[row];
      if (!item) return null;
      const selected = (at: number) => selection.has(items[at]?.id ?? "");
      const on = selection.has(item.id);
      return (
        <Row
          row={row}
          item={item}
          selected={on}
          many={on && selection.size > 1}
          above={on && selected(row - 1)}
          below={on && selected(row + 1)}
          current={row === current}
        />
      );
    },
    [items, selection, current],
  );

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.target !== grid.current) return;
    if (event.key === " " && event.ctrlKey) {
      event.preventDefault();
      setKeyboard(true);
      return select(current, "toggle");
    }
    if (event.key === "Enter" && !event.ctrlKey && !event.shiftKey) {
      event.preventDefault();
      if (selection.size === 0) select(current, "only");
      if (!event.repeat) openSelected({ items: selectedOf(useBin.getState()) });
      return;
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
    setKeyboard(true);
    select(target, event.shiftKey ? "range" : event.ctrlKey ? "none" : "only");
    setReveal({ row: useBin.getState().current });
  };

  const onContextMenu = (event: MouseEvent) => {
    event.preventDefault();
    if (event.button === 2) {
      if (!(event.target as Element).closest("[data-row]")) return;
      return setMenu({ x: event.clientX, y: event.clientY, byKey: false });
    }
    // From the keyboard, the event has no place of its own.
    if (selection.size === 0) select(current, "only");
    const row = document.getElementById(`recycled-${current}`)?.getBoundingClientRect();
    if (row) setMenu({ x: row.left + 46, y: row.bottom - 8, byKey: true });
  };

  return (
    <div
      ref={grid}
      role="grid"
      aria-label={t("recycle-bin.title")}
      aria-rowcount={items.length}
      aria-multiselectable="true"
      aria-activedescendant={`recycled-${current}`}
      tabIndex={0}
      className={css.grid}
      data-page-focus
      data-keyboard={keyboard || undefined}
      onKeyDown={onKeyDown}
      onMouseDown={() => setKeyboard(false)}
      onContextMenu={onContextMenu}
    >
      <div role="row" className={css.columns} onMouseDown={(event) => event.preventDefault()}>
        {COLUMNS.map(({ sort: key, label, name }) => {
          const sorted = sort === key;
          return (
            <span
              key={key}
              role="columnheader"
              className={name}
              aria-sort={sorted ? (descending ? "descending" : "ascending") : undefined}
            >
              <button type="button" tabIndex={-1} onClick={() => sortBy(key)}>
                {t(label)}
                <ArrowDown
                  className={css.direction}
                  data-up={(sorted && !descending) || undefined}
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
        count={items.length}
        rowHeight={rowHeight}
        renderRow={renderRow}
        reveal={reveal}
      />
      {menu && (
        <Menu
          label={t("recycle-bin.selected", { count: selection.size })}
          anchor={menu}
          start={menu.byKey ? "first" : undefined}
          entries={tidyEntries([
            commandEntry("recycle-bin.restore", t),
            commandEntry("recycle-bin.restoreTo", t),
            commandEntry("recycle-bin.properties", t),
            "divider",
            commandEntry("recycle-bin.deletePermanently", t, { danger: true }),
          ])}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}

const howOf = (event: MouseEvent): SelectHow =>
  event.shiftKey ? "range" : event.ctrlKey ? "toggle" : "only";

interface RowProps {
  row: number;
  item: RecycledItem;
  selected: boolean;
  /** One of several selected rows, and whether it touches the next ones. */
  many: boolean;
  above: boolean;
  below: boolean;
  current: boolean;
}

const Row = memo(function Row({ row, item, selected, many, above, below, current }: RowProps) {
  const { bytes } = useText();
  const date = useListDate();
  const { name, kind, originalPath, deletedMs, size } = item;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the grid handles keys
    <div
      id={`recycled-${row}`}
      data-row
      role="row"
      aria-rowindex={row + 1}
      aria-selected={selected}
      data-current={current || undefined}
      data-many={many || undefined}
      data-above={above || undefined}
      data-below={below || undefined}
      className={css.row}
      onMouseDown={(event) => {
        // A press on something selected may be for all of it; `click` decides.
        if (event.button === 0 && (!selected || howOf(event) !== "only")) select(row, howOf(event));
        if (event.button === 2 && !selected) select(row, "only");
      }}
      onClick={(event) => {
        if (selected && howOf(event) === "only") select(row, "only");
      }}
      onDoubleClick={(event) =>
        howOf(event) === "only" && openSelected({ items: selectedOf(useBin.getState()) })
      }
    >
      <span role="gridcell" className={css.name}>
        <Picture of={picturedOf(item)} width={24} height={24} glyph={24} />
        <FileName name={name} extension={name.slice(extensionStart(name, kind === "folder"))} />
      </span>
      <span role="gridcell" className={css.place}>
        <PathText path={parentPath(originalPath)} short />
      </span>
      <span role="gridcell" className={css.date}>
        {date(deletedMs, now())}
      </span>
      <span role="gridcell" className={css.size}>
        {size !== null && bytes(size)}
      </span>
    </div>
  );
});
