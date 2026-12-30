// Changes the order of a list by dragging a handle. The other items make room as it passes.
import { type PointerEvent, type RefObject, useLayoutEffect, useRef, useState } from "react";

const ROOM_MS = 160;

/**
 * The items are the children of `list`, in the order of `ids`. `move` puts the item so many
 * places further.
 */
export function useReorder<Id>(
  list: RefObject<HTMLElement | null>,
  ids: readonly Id[],
  move: (id: Id, by: number) => void,
) {
  const [dragged, setDragged] = useState<Id | null>(null);
  /** Where the pointer took hold of the item, and where the item was then. */
  const start = useRef({ pointer: 0, top: 0 });
  const pointer = useRef(0);
  const tops = useRef(new Map<Id, number>());

  const itemOf = (id: Id) => list.current?.children[ids.indexOf(id)] as HTMLElement | undefined;

  const follow = () => {
    const item = dragged === null ? undefined : itemOf(dragged);
    if (!item) return;
    const by = start.current.top + pointer.current - start.current.pointer - item.offsetTop;
    item.style.transform = `translateY(${by}px)`;
  };

  useLayoutEffect(() => {
    const before = tops.current;
    tops.current = new Map(ids.map((id) => [id, itemOf(id)?.offsetTop ?? 0]));
    for (const [id, top] of tops.current) {
      const from = before.get(id);
      if (from === undefined || from === top || id === dragged) continue;
      if (matchMedia("(prefers-reduced-motion: reduce)").matches || dragged === null) continue;
      itemOf(id)?.animate([{ transform: `translateY(${from - top}px)` }, { transform: "none" }], {
        duration: ROOM_MS,
        easing: "cubic-bezier(0.2, 0, 0, 1)",
      });
    }
    follow();
  });

  const stop = () => {
    if (dragged !== null) itemOf(dragged)?.style.removeProperty("transform");
    setDragged(null);
  };

  return {
    dragged,
    /** For the handle of an item. */
    handle: (id: Id) => ({
      onPointerDown: (event: PointerEvent) => {
        const item = itemOf(id);
        if (event.button !== 0 || !item) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        start.current = { pointer: event.clientY, top: item.offsetTop };
        pointer.current = event.clientY;
        setDragged(id);
      },
      onPointerMove: (event: PointerEvent) => {
        const item = itemOf(id);
        if (dragged !== id || !item) return;
        pointer.current = event.clientY;
        const top = start.current.top + event.clientY - start.current.pointer;
        const at = ids.indexOf(id);
        const next = item.nextElementSibling as HTMLElement | null;
        const previous = item.previousElementSibling as HTMLElement | null;
        // Past the middle of its neighbour.
        if (next && at < ids.length - 1) {
          if (top + item.offsetHeight > next.offsetTop + next.offsetHeight / 2) return move(id, 1);
        }
        if (previous && top < previous.offsetTop + previous.offsetHeight / 2) return move(id, -1);
        follow();
      },
      onPointerUp: stop,
      onLostPointerCapture: stop,
    }),
  };
}
