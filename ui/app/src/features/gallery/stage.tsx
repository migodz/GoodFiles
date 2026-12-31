// The items of the gallery where their layout puts them. Like `VirtualRows` of the kit, but for
// items of different sizes, which are known only after the folder is on screen.
import type { Listing, VisualInfo } from "@goodfiles/contracts";
import type { Reveal } from "@goodfiles/kit";
import {
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { useFolder } from "../folder/store";
import { type Arrangement, type Layout, layOut, partOf } from "./layout";
import css from "./stage.module.css";
import { Tile } from "./tile";
import { Visuals } from "./visuals";

/** Pixels drawn above and below the visible part, once the first picture is on screen. */
const OVERSCAN = 800;
/** Without a jump for this long, the items around the visible part are drawn too. */
const SETTLED_MS = 100;
/** Without scrolling for this long, items above the visible part may take their final size. */
const REST_MS = 150;
/** Longer than this, nobody waits for sizes: the items appear with the usual one. */
const PATIENCE_MS = 300;
/** Between an item that is scrolled to and the edge. Room for the ring around it. */
const MARGIN = 12;

/** What stays in place when the layout changes: a point of an item, and where it is seen. */
export interface Held {
  id: number;
  /** 0 at the upper edge of the item, 1 at the lower one. */
  share: number;
  /** Distance from the top of the visible part. */
  at: number;
}

interface Drawn {
  /** Row in each element, -1 when it has none. An item keeps its element while it is drawn. */
  slots: readonly number[];
  /** Items outside the visible part are still those of an earlier position. */
  partial: boolean;
}

interface Props {
  listing: Listing;
  path: string;
  /** Grows when the rows change. */
  version: number;
  arrangement: Arrangement;
  size: number;
  /** This many rows at the beginning are folders. */
  folders: number;
  /** The window is lower than 800 px. */
  low: boolean;
  reveal: Reveal | null;
  slow: boolean;
  /** Receives the layout, for the keys. */
  layoutRef: RefObject<Layout | null>;
  /** The next layout keeps this in place, and not what it would choose. */
  holds: RefObject<Held | null>;
}

const scrollerOf = (stage: HTMLElement | null) =>
  stage?.closest<HTMLElement>("[data-scroll-area]") ?? null;

/** Elements for the rows that are drawn next. Those of rows that leave are used again. */
export function assign(before: readonly number[], rows: readonly number[]): number[] {
  const wanted = new Set(rows);
  const slots = before.map((row) => (wanted.delete(row) ? row : -1));
  let free = 0;
  for (const row of wanted) {
    while (free < slots.length && slots[free] !== -1) free++;
    slots[free] = row;
  }
  return slots;
}

export function Stage(props: Props) {
  const { listing, path, version, arrangement, size, folders, low, reveal, slow } = props;
  const { layoutRef, holds } = props;
  const box = useRef<HTMLDivElement>(null);
  const current = useFolder((folder) => folder.current);
  const selection = useFolder((folder) => folder.selection);
  const [width, setWidth] = useState(0);
  const [margin, setMargin] = useState(0);
  const [drawn, setDrawn] = useState<Drawn>({ slots: [], partial: false });
  const [hovered, setHovered] = useState<number | null>(null);
  /** Grows when pictures become known, and when their sizes are used. */
  const [, setArrivals] = useState(0);
  const [sizes, setSizes] = useState(0);
  const [ready, setReady] = useState(false);
  const arrived = useRef<(rows: readonly number[]) => void>(() => undefined);
  const [visuals] = useState(
    () => new Visuals({ listing, path, slow, arrived: (rows) => arrived.current(rows) }),
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` and `sizes` stand for what is read here
  const layout = useMemo(() => {
    if (width === 0) return null;
    const { rows } = listing;
    visuals.recall();
    const plan = { arrangement, width, low, size, folders, rows, ratioOf: visuals.ratioOf };
    return layOut(plan, layoutRef.current);
  }, [listing, version, arrangement, width, low, size, folders, sizes, visuals, layoutRef]);

  const latest = useRef(drawn);
  /** The page has just set the position itself. */
  const jumping = useRef(false);
  const settled = useRef<ReturnType<typeof setTimeout>>(undefined);
  const lastScroll = useRef(Number.NEGATIVE_INFINITY);
  /** Where the page put the position last. */
  const own = useRef(-1);
  const held = useRef<Held | null>(null);
  const arranged = useRef(arrangement);
  const visible = useRef({ from: 0, to: 0 });
  const revealed = useRef<Reveal>(null);

  const update = useCallback(
    (settling = false) => {
      const view = scrollerOf(box.current);
      if (!view || !box.current || !layout) return;
      const top = view.getBoundingClientRect().top - box.current.getBoundingClientRect().top;
      const bottom = top + view.clientHeight;
      const seen = layout.between(top, bottom);
      visible.current = { from: seen[0] ?? 0, to: (seen.at(-1) ?? -1) + 1 };
      if (visuals.placed(visible.current.from, visible.current.to)) setReady(true);
      held.current = top > 0 ? heldIn(layout, listing, seen, top) : null;

      const now = latest.current;
      const jumps = jumping.current || view.hasAttribute("data-dragged");
      jumping.current = false;
      const shown = new Set(now.slots);
      const far = now.partial || seen.some((row) => !shown.has(row));
      const partial = !settling && jumps && far && now.slots.length > 0;
      clearTimeout(settled.current);
      if (partial) settled.current = setTimeout(() => update(true), SETTLED_MS);
      else visuals.want(visible.current.from, visible.current.to, version, folders);
      const rows = partial ? seen : layout.between(top - margin, bottom + margin);
      const count = now.slots.reduce((sum, row) => sum + (row >= 0 ? 1 : 0), 0);
      const same = rows.length === count && rows.every((row) => shown.has(row));
      if (same && partial === now.partial) return;
      latest.current = { slots: assign(now.slots, rows), partial };
      setDrawn(latest.current);
    },
    [layout, listing, margin, version, folders, visuals],
  );
  useEffect(() => () => clearTimeout(settled.current), []);

  useLayoutEffect(() => {
    const stage = box.current;
    if (!stage) return;
    const measure = () => setWidth(stage.clientWidth);
    measure();
    // Within the same frame, or the items would be drawn in the old width first.
    const resized = new ResizeObserver(() => flushSync(measure));
    resized.observe(stage);
    return () => resized.disconnect();
  }, []);

  useLayoutEffect(() => {
    const view = scrollerOf(box.current);
    if (!view) return;
    const scrolled = () => {
      if (view.scrollTop !== own.current) lastScroll.current = performance.now();
      flushSync(() => update());
    };
    const resized = new ResizeObserver(() => flushSync(() => update()));
    resized.observe(view);
    view.addEventListener("scroll", scrolled, { passive: true });
    return () => {
      resized.disconnect();
      view.removeEventListener("scroll", scrolled);
    };
  }, [update]);

  // Position first, so that only items at the final one are drawn.
  useLayoutEffect(() => {
    const view = scrollerOf(box.current);
    const stage = box.current;
    if (!view || !stage || !layout) return;
    const before = view.scrollTop;
    const scrollTo = (position: number) => {
      view.scrollTop = position;
      own.current = view.scrollTop;
      if (view.scrollTop !== before) jumping.current = true;
    };
    const topNow = () => view.getBoundingClientRect().top - stage.getBoundingClientRect().top;

    if (layoutRef.current !== layout) {
      let keep = holds.current ?? held.current;
      const chosen = chosenIn(listing);
      if (arranged.current !== arrangement && chosen !== null && keep?.id !== chosen) {
        // The tools are above the items, so whoever uses them has often scrolled away from it.
        keep = { id: chosen, share: 0.5, at: view.clientHeight / 2 };
      }
      arranged.current = arrangement;
      holds.current = null;
      layoutRef.current = layout;
      const row = keep ? listing.rowOf(keep.id) : -1;
      if (keep && row >= 0) {
        const { y, height } = layout.at(row);
        scrollTo(view.scrollTop + y + keep.share * height - keep.at - topNow());
      }
    }
    if (reveal && reveal !== revealed.current) {
      revealed.current = reveal;
      if ("top" in reveal) scrollTo(reveal.top);
      else {
        const style = getComputedStyle(stage);
        const covered = (edge: string) =>
          Number.parseFloat(style.getPropertyValue(`--covered-${edge}`)) || 0;
        const { y, height } = layout.at(reveal.row);
        const from = y - topNow() - covered("top") - MARGIN;
        const to = y + height - topNow() - (view.clientHeight - covered("bottom")) + MARGIN;
        // The first line also shows what stands above the items.
        if (y === 0) scrollTo(0);
        else if (reveal.first || from < 0) scrollTo(view.scrollTop + from);
        else if (to > 0) scrollTo(view.scrollTop + to);
      }
    }
    update();
  }, [layout, arrangement, reveal, update, listing, layoutRef, holds]);

  // Sizes change the layout only where that disturbs nobody.
  const pending = useRef<ReturnType<typeof setTimeout>>(undefined);
  useLayoutEffect(() => {
    if (arrangement === "files" || arrangement === "grid") {
      setReady(true);
      arrived.current = () => {
        // For another arrangement.
        visuals.use();
        setArrivals((count) => count + 1);
      };
      return;
    }
    const known = () => {
      const { from, to } = visible.current;
      // Everything that has an influence on where the visible items stand.
      return arrangement === "masonry"
        ? visuals.answered(folders, to)
        : visuals.answered(partOf(from, folders).from, partOf(to - 1, folders).to);
    };
    const settle = () => {
      const { from, to } = visible.current;
      if (to === 0) return;
      if (visuals.placed(from, to)) setReady(true);
      clearTimeout(pending.current);
      const dragged = scrollerOf(box.current)?.hasAttribute("data-dragged");
      if (!known()) return;
      if (dragged || performance.now() - lastScroll.current < REST_MS) {
        pending.current = setTimeout(settle, REST_MS);
      } else {
        visuals.use();
        setSizes((count) => count + 1);
      }
    };
    arrived.current = (rows) => {
      setArrivals((count) => count + 1);
      const first = rows[0] ?? 0;
      const moves = arrangement === "masonry" ? first : partOf(first, folders).from;
      if (moves < visible.current.to) return settle();
      visuals.use(rows);
      setSizes((count) => count + 1);
    };
    settle();
    return () => clearTimeout(pending.current);
  }, [arrangement, folders, visuals]);

  useEffect(() => {
    const timer = setTimeout(() => setReady(true), PATIENCE_MS);
    return () => clearTimeout(timer);
  }, []);

  useLayoutEffect(() => {
    visuals.open();
    return () => visuals.close();
  }, [visuals]);

  useEffect(() => {
    // The frame with the visible items is finished when the message arrives.
    const finished = new MessageChannel();
    finished.port1.onmessage = () => setMargin(OVERSCAN);
    const frame = requestAnimationFrame(() => finished.port2.postMessage(null));
    return () => {
      cancelAnimationFrame(frame);
      finished.port1.close();
    };
  }, []);

  const again = useCallback((id: number) => visuals.again(id), [visuals]);
  const hover = (event: PointerEvent) => {
    const row = (event.target as Element).closest<HTMLElement>("[data-row]")?.dataset.row;
    setHovered(row === undefined ? null : listing.idAt(Number(row)));
  };
  const pictures = arrangement !== "files";
  return (
    <div
      ref={box}
      role="presentation"
      className={css.stage}
      data-waiting={!ready || undefined}
      style={{ height: layout?.height ?? 0 }}
      onPointerOver={hover}
      onPointerLeave={() => setHovered(null)}
    >
      {layout &&
        drawn.slots.map((row, slot) => {
          const id = row < listing.rows ? listing.idAt(row) : null;
          if (id === null) return null;
          const { x, y, width: across, height } = layout.at(row);
          const selected = selection.has(id);
          const only = selected && selection.size === 1;
          const info: VisualInfo | undefined = visuals.info(id);
          return (
            <Tile
              // biome-ignore lint/suspicious/noArrayIndexKey: the elements are what stays
              key={slot}
              listing={listing}
              row={row}
              version={version}
              x={x}
              y={y}
              width={across}
              height={height}
              look={row < folders ? "folder" : pictures ? "picture" : "file"}
              info={info}
              current={row === current}
              selected={selected}
              many={selected && !only}
              bar={pictures && (hovered === id || (only && arrangement !== "grid"))}
              again={again}
            />
          );
        })}
    </div>
  );
}

/** Where the keyboard is, if that item is selected. */
function chosenIn(listing: Listing): number | null {
  const { current, selection } = useFolder.getState();
  const id = listing.idAt(current);
  return id !== null && selection.has(id) ? id : null;
}

/** The selected item, or else the first one that is seen completely. */
function heldIn(
  layout: Layout,
  listing: Listing,
  seen: readonly number[],
  top: number,
): Held | null {
  const chosen = chosenIn(listing);
  const row =
    seen.find((each) => chosen !== null && listing.idAt(each) === chosen) ??
    seen.find((each) => layout.at(each).y >= top) ??
    seen[0];
  const id = row === undefined ? null : listing.idAt(row);
  return row === undefined || id === null ? null : { id, share: 0, at: layout.at(row).y - top };
}

/** The point of an item that is under the pointer. */
export function heldAt(view: HTMLElement, listing: Listing, x: number, y: number): Held | null {
  const under = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-row]");
  const id = under ? listing.idAt(Number(under.dataset.row)) : null;
  if (!under || id === null) return null;
  const { top, height } = under.getBoundingClientRect();
  return { id, share: (y - top) / height, at: y - view.getBoundingClientRect().top };
}
