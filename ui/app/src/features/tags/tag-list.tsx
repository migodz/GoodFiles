import type { Tag, TaggedItem } from "@goodfiles/contracts";
import { IconButton, Menu, MenuButton, tip } from "@goodfiles/kit";
import { DotsSixVertical, DotsThree, Eye, EyeSlash } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  useEffect,
  useRef,
  useState,
} from "react";
import { useText } from "../../core/environment";
import { useLocations } from "../../core/locations";
import { navigate } from "../../core/navigation";
import { useTags } from "../../core/tags";
import { pathSteps } from "../operations/paths";
import { Picture, type Pictured } from "../operations/pictures";
import { openPanel } from "../operations/side-panel";
import { changeTag, moveTag, selectTag, useOf, useSelectedTag } from "./store";
import { useTagEntries } from "./tag-entries";
import css from "./tag-list.module.css";
import { useDrag } from "./use-drag";

export const picturedOf = ({ path, kind, taggedMs }: TaggedItem): Pictured => ({
  item: { kind: "path", path },
  id: path,
  kind,
  modifiedMs: taggedMs,
});

const open = (tag: Tag) => navigate.to({ kind: "tag", tag: tag.id });

/** What the arrow keys reach within a row: the row itself, then its two buttons. */
const CELLS = ["row", "sidebar", "more"] as const;

export function TagList({ onRename }: { onRename: () => void }) {
  const { t } = useText();
  const tags = useTags((state) => state.tags);
  const selected = useSelectedTag();
  const list = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const [cell, setCell] = useState(0);
  const [keyboard, setKeyboard] = useState(false);
  const [menu, setMenu] = useState<{ tag: Tag; x: number; y: number; byKey: boolean } | null>(null);
  const [said, setSaid] = useState("");
  const ids = tags.map(({ id }) => id);

  const move = (tag: Tag, to: number) => {
    const at = moveTag(tag.id, to);
    if (at !== null) setSaid(t("tags.reordered", { name: tag.name, index: at + 1 }));
  };
  const { dragged, line, handle } = useDrag(list, ids, (id, to) => {
    const tag = tags.find((each) => each.id === id);
    if (tag) move(tag, to);
  });

  useEffect(() => {
    if (!document.activeElement?.matches(":focus-visible")) {
      grid.current?.focus({ preventScroll: true });
    }
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: also when it has moved
  useEffect(() => {
    const row = list.current?.querySelector("[aria-selected='true']");
    row?.scrollIntoView({ block: "nearest" });
  }, [selected?.id, tags]);

  const onKeyDown = (event: KeyboardEvent) => {
    if (!selected || event.ctrlKey) return;
    if (event.target !== grid.current) {
      // A button of a row has the keyboard after its menu has closed.
      if (event.key !== "F2" || !grid.current?.contains(event.target as Node)) return;
    }
    const at = ids.indexOf(selected.id);
    const run = (action: () => void) => {
      event.preventDefault();
      setKeyboard(true);
      action();
    };
    const by = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (event.altKey) {
      if (by && event.shiftKey) run(() => move(selected, at + by));
      return;
    }
    const go = (to: number) => {
      const next = tags[Math.min(Math.max(to, 0), tags.length - 1)];
      if (next) selectTag(next.id);
    };
    if (by) return run(() => go(at + by));
    switch (event.key) {
      case "Home":
        return run(() => go(0));
      case "End":
        return run(() => go(tags.length - 1));
      case "ArrowRight":
        return run(() => setCell(Math.min(cell + 1, CELLS.length - 1)));
      case "ArrowLeft":
        return run(() => setCell(Math.max(cell - 1, 0)));
      case "F2":
        return run(onRename);
      case "Enter":
      case " ":
        if (event.repeat) return event.preventDefault();
        return run(() => {
          if (CELLS[cell] === "sidebar") changeTag(selected.id, { sidebar: !selected.sidebar });
          else if (CELLS[cell] === "more") openMenuOf(selected);
          else if (event.key === "Enter") open(selected);
        });
    }
  };
  const openMenuOf = (tag: Tag) => {
    const row = document.getElementById(`tag-${tag.id}`)?.getBoundingClientRect();
    if (row) setMenu({ tag, x: row.right - 38, y: row.bottom - 14, byKey: true });
  };
  const onContextMenu = (event: MouseEvent) => {
    event.preventDefault();
    if (event.button !== 2) return selected && openMenuOf(selected);
    const row = (event.target as Element).closest<HTMLElement>("[role='row'][id]");
    const tag = tags.find(({ id }) => `tag-${id}` === row?.id);
    if (!tag) return;
    selectTag(tag.id);
    setMenu({ tag, x: event.clientX, y: event.clientY, byKey: false });
  };
  return (
    <div
      ref={grid}
      role="grid"
      aria-label={t("tags.title")}
      aria-rowcount={tags.length}
      aria-activedescendant={selected && `tag-${selected.id}${cell === 0 ? "" : `-${CELLS[cell]}`}`}
      tabIndex={0}
      className={css.grid}
      data-page-focus
      data-keyboard={keyboard || undefined}
      onKeyDown={onKeyDown}
      onMouseDown={() => {
        setKeyboard(false);
        setCell(0);
      }}
      onContextMenu={onContextMenu}
    >
      <div role="row" className={css.columns}>
        <span role="columnheader" className={css.nameColumn}>
          {t("tags.name")}
        </span>
        <span role="columnheader" className={css.count}>
          {t("tags.columnItems")}
        </span>
        <span role="columnheader" className={css.sidebar}>
          {t("tags.columnSidebar")}
        </span>
        <span className={css.more} />
      </div>
      <div ref={list} role="rowgroup" className={css.rows}>
        {tags.map((tag, i) => (
          <Row
            key={tag.id}
            tag={tag}
            row={i}
            selected={tag === selected}
            cell={tag === selected ? cell : 0}
            dragged={dragged === tag.id}
            line={line === i ? "above" : line === tags.length && i === line - 1 ? "below" : null}
            handle={tags.length > 1 ? handle(tag.id) : null}
            onRename={onRename}
          />
        ))}
      </div>
      <span role="status" className={css.said}>
        {said}
      </span>
      {menu && (
        <RowMenu key={menu.tag.id} {...menu} onRename={onRename} onClose={() => setMenu(null)} />
      )}
    </div>
  );
}

interface RowMenuProps {
  tag: Tag;
  x: number;
  y: number;
  byKey: boolean;
  onRename: () => void;
  onClose: () => void;
}

function RowMenu({ tag, x, y, byKey, onRename, onClose }: RowMenuProps) {
  return (
    <Menu
      label={tag.name}
      anchor={{ x, y }}
      start={byKey ? "first" : undefined}
      entries={useTagEntries(tag, onRename)}
      onClose={onClose}
    />
  );
}

interface RowProps {
  tag: Tag;
  row: number;
  selected: boolean;
  cell: number;
  dragged: boolean;
  line: "above" | "below" | null;
  handle: Record<string, (event: PointerEvent) => void> | null;
  onRename: () => void;
}

function Row({ tag, row, selected, cell, dragged, line, handle, onRename }: RowProps) {
  const { t, number } = useText();
  const use = useOf(tag.id);
  const entries = useTagEntries(tag, onRename);
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the grid handles keys
    <div
      id={`tag-${tag.id}`}
      role="row"
      aria-rowindex={row + 1}
      aria-selected={selected}
      className={css.row}
      data-dragged={dragged || undefined}
      data-line={line ?? undefined}
      data-current={(selected && cell === 0) || undefined}
      onClick={(event) => {
        selectTag(tag.id);
        if (!(event.target as Element).closest("button, [data-handle]")) openPanel();
      }}
      onDoubleClick={(event) => {
        if (!(event.target as Element).closest("button, [data-handle]")) open(tag);
      }}
    >
      <span
        className={css.handle}
        data-handle
        {...(handle && { ...tip(t("tags.dragToReorder")), ...handle })}
      >
        {handle && <DotsSixVertical size={16} aria-hidden />}
      </span>
      <span className={css.plate} data-color={tag.color} aria-hidden>
        <span />
      </span>
      <span role="gridcell" className={css.name}>
        <strong>{tag.name}</strong>
        <span className={css.folders}>
          <Folders tag={tag.id} />
        </span>
      </span>
      <span className={css.latest} aria-hidden>
        {use.latest.map((item) => (
          <Picture
            key={item.path}
            of={picturedOf(item)}
            width={34}
            height={26}
            glyph={18}
            ground={css.thumb}
          />
        ))}
      </span>
      <span
        role="gridcell"
        className={css.count}
        aria-label={t("tags.usage", { count: use.items })}
      >
        {number(use.items)}
      </span>
      <span
        role="gridcell"
        id={`tag-${tag.id}-sidebar`}
        className={css.sidebar}
        data-hidden={!tag.sidebar || undefined}
        data-current={cell === 1 || undefined}
      >
        <IconButton
          icon={tag.sidebar ? Eye : EyeSlash}
          label={t(tag.sidebar ? "tags.hideFromSidebar" : "tags.showInSidebar")}
          tabIndex={-1}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => changeTag(tag.id, { sidebar: !tag.sidebar })}
        />
      </span>
      <span
        role="gridcell"
        id={`tag-${tag.id}-more`}
        className={css.more}
        data-current={cell === 2 || undefined}
      >
        <MenuButton label={tag.name} entries={entries} align="end">
          {(trigger) => (
            <IconButton
              icon={DotsThree}
              label={t("operations.moreActions")}
              tabIndex={-1}
              {...trigger}
            />
          )}
        </MenuButton>
      </span>
    </div>
  );
}

/** Where most of the items are. */
function Folders({ tag }: { tag: string }) {
  const { t } = useText();
  const { folders, mainFolders } = useOf(tag);
  const locations = useLocations((state) => state.items);
  const names = mainFolders.map((path) => pathSteps(path, locations).at(-1) ?? path);
  const [first, second] = names;
  if (first === undefined) return t("tags.unused");
  const all = second === undefined ? first : t("tags.twoFolders", { first, second });
  if (folders <= names.length) return all;
  return t("tags.folderSummary", { folders: all, count: folders });
}
