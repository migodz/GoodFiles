// A second view for tests, and the shortest example of how to write one. Only the build with
// sample data contains it.
import { FileGlyph, FileName, VirtualRows } from "@goodfiles/kit";
import { GridNine } from "@phosphor-icons/react";
import { useCallback, useMemo, useRef } from "react";
import { defineFeature, type FolderViewProps, features, installFeatures } from "../../core/feature";
import { itemId, itemKeys, itemProps, useItemFocus } from "./items";
import css from "./sample-view.module.css";
import { useFolder } from "./store";

const ACROSS = 4;
const HEIGHT = 120;

function Tiles({ title, scroller }: FolderViewProps) {
  const { listing, version, current, selection, reveal } = useFolder();
  const box = useRef<HTMLDivElement>(null);
  useItemFocus(box);

  // One object for each `reveal`, or every drawing would scroll again.
  const lineToReveal = useMemo(
    () =>
      reveal && "row" in reveal ? { ...reveal, row: Math.floor(reveal.row / ACROSS) } : reveal,
    [reveal],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` stands for the rows
  const renderRow = useCallback(
    (line: number) => (
      <div role="presentation" className={css.line}>
        {Array.from({ length: ACROSS }, (_, i) => {
          const row = line * ACROSS + i;
          const entry = listing?.entryAt(row);
          if (!entry) return null;
          const state = { current: row === current, selected: selection.has(entry.id) };
          return (
            <div key={entry.id} role="option" {...itemProps(row, state)} className={css.tile}>
              <FileGlyph kind={entry.kind} size={48} />
              <FileName name={entry.name} extension={entry.extension} />
            </div>
          );
        })}
      </div>
    ),
    [version, listing, current, selection],
  );
  const leadsTo = (key: string, from: number) => {
    const page = Math.floor((scroller.current?.clientHeight ?? 0) / HEIGHT) * ACROSS;
    const steps: Record<string, number> = {
      ArrowLeft: -1,
      ArrowRight: 1,
      ArrowUp: -ACROSS,
      ArrowDown: ACROSS,
      PageUp: -page,
      PageDown: page,
    };
    const step = steps[key];
    return step === undefined ? undefined : from + step;
  };
  if (!listing) return null;
  return (
    <div
      ref={box}
      role="listbox"
      aria-label={title}
      aria-multiselectable="true"
      className={css.tiles}
      aria-activedescendant={itemId(current)}
      tabIndex={0}
      {...itemKeys(leadsTo)}
    >
      <VirtualRows
        key={listing.id}
        count={Math.ceil(listing.rows / ACROSS)}
        rowHeight={HEIGHT}
        renderRow={renderRow}
        reveal={lineToReveal}
      />
    </div>
  );
}

/** Only the list and this view, or only the list, whatever other features bring. */
export function installSampleView(alone: boolean): void {
  const others = features().map((feature) => {
    if (feature.id === "folder") return feature;
    const { toolbar: _, ...slots } = feature.slots ?? {};
    return { ...feature, slots, folderViews: [] };
  });
  const sample = defineFeature({
    id: "sample",
    folderViews: [{ id: "sample.tiles", icon: GridNine, order: 2, component: Tiles }],
  });
  installFeatures(alone ? others : [...others, sample]);
}
