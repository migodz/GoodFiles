// The menu of the right mouse button for files and for the folder itself.
import { useEffect } from "react";
import { create } from "zustand";
import { later, laterRun } from "../../core/later";
import { showError } from "../../core/notice";
import { select } from "../folder/store";
import { type OpenedAt, placeOfCurrent, ROW_LIST } from "./place";
import { type Chosen, chosen, openedFolder } from "./selected";

interface Shown extends OpenedAt {
  /** What the menu is about. */
  of: Chosen;
}

const useMenu = create<{ at: Shown | null }>(() => ({ at: null }));

const FolderEntries = later(
  () => import("./folder-entries").then((m) => m.FolderEntries),
  () => useMenu.setState({ at: null }),
);

/** Where the menu of Windows is to open. */
let point = { x: 0, y: 0 };
const showWindows = laterRun<{ of: Chosen; at: typeof point }>(
  () =>
    import("./system").then(
      (m) =>
        ({ of, at }) =>
          m.showSystemMenu(of, at),
    ),
  () => ({ of: chosen(), at: point }),
);

/** What the menu is for, unless it is selected already together with others. */
function selectUnder(target: Element): void {
  const row = target.closest("[id^='folder-row-']");
  if (row && row.getAttribute("aria-selected") !== "true") {
    select(Number(row.id.slice("folder-row-".length)));
  }
}

const open = (at: OpenedAt) => useMenu.setState({ at: { ...at, of: chosen() } });

/** Opens above the list of the folder page. */
export function FolderMenu() {
  const at = useMenu((state) => state.at);
  useEffect(() => {
    const onContextMenu = (event: MouseEvent) => {
      const target = event.target as Element;
      const page = target.closest("[data-scroll-area]");
      if (!openedFolder() || event.defaultPrevented) return;
      if (!page || target.closest("input, textarea") || !document.querySelector(ROW_LIST)) return;
      event.preventDefault();
      if (event.button === 2 && event.shiftKey) {
        selectUnder(target);
        point = { x: event.clientX, y: event.clientY };
        showWindows().catch(showError);
        return;
      }
      // From the keyboard, the event has no place of its own.
      if (event.button !== 2) return open(placeOfCurrent());
      selectUnder(target);
      open({ x: event.clientX, y: event.clientY, byKey: false });
    };
    addEventListener("contextmenu", onContextMenu);
    return () => removeEventListener("contextmenu", onContextMenu);
  }, []);
  if (!at) return null;
  // Another place is another menu. The one before may still be on its way out.
  const close = () => useMenu.setState((shown) => (shown.at === at ? { at: null } : shown));
  return <FolderEntries key={`${at.x},${at.y}`} at={at} onClose={close} />;
}
