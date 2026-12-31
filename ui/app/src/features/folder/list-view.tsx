// The items of a folder in rows, with columns that sort them.
import { FileGlyph, FileName, VirtualRows } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { ArrowDown } from "@phosphor-icons/react";
import { memo, useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import type { FolderViewProps } from "../../core/feature";
import { formatDate } from "./format-date";
import { itemId, itemKeys, itemProps, useItemFocus } from "./items";
import css from "./list-view.module.css";
import { descendingNext, useFolder } from "./store";

const compactQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compactQuery.addEventListener("change", changed);
  return () => compactQuery.removeEventListener("change", changed);
};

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

export function ListView({ title, scroller }: FolderViewProps) {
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

  useItemFocus(grid);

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

  const leadsTo = (key: string, from: number): number | undefined => {
    const page = Math.floor((scroller.current?.clientHeight ?? 0) / rowHeight) - 1;
    return { ArrowDown: from + 1, ArrowUp: from - 1, PageDown: from + page, PageUp: from - page }[
      key
    ];
  };

  if (!listing) return null;
  return (
    <div
      ref={grid}
      role="grid"
      aria-label={title}
      aria-rowcount={listing.rows}
      aria-multiselectable="true"
      aria-activedescendant={itemId(current)}
      className={css.grid}
      data-keyboard={keyboard || undefined}
      tabIndex={0}
      {...itemKeys(leadsTo)}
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

const Row = memo(function Row({ index, current, selected, many, above, below }: RowProps) {
  const text = useText();
  const entry = useFolder.getState().listing?.entryAt(index);
  if (!entry) return null;
  return (
    <div
      {...itemProps(index, { current, selected })}
      role="row"
      aria-rowindex={index + 1}
      data-many={many || undefined}
      data-above={above || undefined}
      data-below={below || undefined}
      className={css.row}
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

/** Outlines of rows while the first ones are on their way. */
export function ListPlaceholder() {
  return (
    <div aria-hidden="true" data-items className={css.placeholder}>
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
