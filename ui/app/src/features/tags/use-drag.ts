// Drags a row by its handle to another place, which a line shows. Nothing moves until it is
// dropped, and Esc gives up.
import { type PointerEvent, type RefObject, useEffect, useState } from "react";

interface Dragged {
  id: string;
  /** The line stands before this row; after the last one it is the number of rows. */
  before: number;
}

/** The rows are the children of `list`, in the order of `ids`. */
export function useDrag(
  list: RefObject<HTMLElement | null>,
  ids: readonly string[],
  drop: (id: string, to: number) => void,
) {
  const [dragged, setDragged] = useState<Dragged | null>(null);
  const active = dragged !== null;
  useEffect(() => {
    if (!active) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setDragged(null);
    };
    addEventListener("keydown", onKeyDown, { capture: true });
    return () => removeEventListener("keydown", onKeyDown, { capture: true });
  }, [active]);

  const placeAt = (y: number): number => {
    const rows = [...(list.current?.children ?? [])].slice(0, ids.length);
    const at = rows.findIndex((row) => {
      const { top, height } = row.getBoundingClientRect();
      return y < top + height / 2;
    });
    return at < 0 ? ids.length : at;
  };
  const from = dragged ? ids.indexOf(dragged.id) : -1;
  /** Taking the row out moves those after it up by one. */
  const to = dragged ? (dragged.before > from ? dragged.before - 1 : dragged.before) : from;

  return {
    dragged: dragged?.id ?? null,
    /** Row that the line stands before, `null` where nothing would change. */
    line: dragged && to !== from ? dragged.before : null,
    handle: (id: string) => ({
      onPointerDown: (event: PointerEvent) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        setDragged({ id, before: ids.indexOf(id) });
      },
      onPointerMove: (event: PointerEvent) => {
        if (dragged?.id !== id) return;
        const before = placeAt(event.clientY);
        if (before !== dragged.before) setDragged({ id, before });
      },
      onPointerUp: () => {
        if (dragged?.id === id && to !== from) drop(id, to);
        setDragged(null);
      },
      onPointerCancel: () => setDragged(null),
    }),
  };
}
