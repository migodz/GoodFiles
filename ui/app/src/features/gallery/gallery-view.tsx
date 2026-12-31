// Shows the items of a folder as pictures: photographs up to their edges in one of three
// arrangements, and folders with other files as plates with their names.
import tokens from "@goodfiles/tokens/tokens.json";
import { useEffect, useRef, useSyncExternalStore } from "react";
import type { FolderViewProps } from "../../core/feature";
import { useSettings } from "../../core/settings";
import { itemId, itemKeys, useItemFocus } from "../folder/items";
import { useFolder } from "../folder/store";
import css from "./gallery-view.module.css";
import type { Layout } from "./layout";
import { type Held, heldAt, Stage } from "./stage";
import { SIZE, setSize, sizeNow, useArrangement, useContents, validSize } from "./store";

const lowQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchLow = (changed: () => void) => {
  lowQuery.addEventListener("change", changed);
  return () => lowQuery.removeEventListener("change", changed);
};

/** Turning the wheel this far changes the size by one step. Touchpads send many small parts. */
const WHEEL_STEP = 60;

export function GalleryView({ title, scroller }: FolderViewProps) {
  const { listing, version, current, reveal, keyboard, opened, path } = useFolder();
  const size = validSize(useSettings((all) => all[SIZE]));
  const low = useSyncExternalStore(watchLow, () => lowQuery.matches);
  const chosen = useArrangement();
  const box = useRef<HTMLDivElement>(null);
  const layoutRef = useRef<Layout | null>(null);
  const holds = useRef<Held | null>(null);
  useItemFocus(box);

  const { folders, pictures } = useContents();

  useEffect(() => {
    const area = scroller.current;
    if (!area) return;
    let turned = 0;
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey) return;
      // Otherwise the whole page would become larger.
      event.preventDefault();
      if (Math.sign(event.deltaY) !== Math.sign(turned)) turned = 0;
      turned += event.deltaY;
      if (Math.abs(turned) < WHEEL_STEP) return;
      const next = sizeNow() - Math.sign(turned);
      turned = 0;
      const { listing: shown } = useFolder.getState();
      if (!shown || validSize(next) !== next) return;
      holds.current = heldAt(area, shown, event.clientX, event.clientY);
      setSize(next);
    };
    area.addEventListener("wheel", onWheel, { passive: false });
    return () => area.removeEventListener("wheel", onWheel);
  }, [scroller]);

  const leadsTo = (key: string, from: number): number | undefined => {
    const layout = layoutRef.current;
    if (!layout) return undefined;
    const page = scroller.current?.clientHeight ?? 0;
    switch (key) {
      case "ArrowLeft":
        return from - 1;
      case "ArrowRight":
        return from + 1;
      case "ArrowUp":
        return layout.above(from);
      case "ArrowDown":
        return layout.below(from);
      case "PageUp":
        return layout.further(from, -page);
      case "PageDown":
        return layout.further(from, page);
    }
    return undefined;
  };

  if (!listing) return null;
  return (
    <div
      ref={box}
      role="listbox"
      aria-label={title}
      aria-multiselectable="true"
      aria-activedescendant={itemId(current)}
      className={css.gallery}
      data-keyboard={keyboard || undefined}
      tabIndex={0}
      {...itemKeys(leadsTo)}
    >
      <Stage
        key={listing.id}
        listing={listing}
        path={opened?.path ?? path ?? ""}
        version={version}
        arrangement={pictures ? chosen : "files"}
        size={size}
        folders={folders}
        low={low}
        reveal={reveal}
        slow={opened?.capabilities.isNetwork ?? false}
        layoutRef={layoutRef}
        holds={holds}
      />
    </div>
  );
}
