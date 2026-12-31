// The menu of the right mouse button for files and for the folder itself.
import { useEffect, useState } from "react";
import { later, laterRun } from "../../core/later";
import { showError } from "../../core/notice";
import { select } from "../folder/store";
import { type OpenedAt, placeOfCurrent, ROW_LIST } from "./place";
import { openedFolder } from "./selected";

const FolderEntries = later(() => import("./folder-entries").then((m) => m.FolderEntries));
const showSystemMenu = laterRun(() => import("./system").then((m) => m.showSystemMenu));
const showWindows = (at: { x: number; y: number }) =>
  void Promise.resolve(showSystemMenu(at)).catch(showError);

/** What the menu is for, unless it is selected already together with others. */
function selectUnder(target: Element): void {
  const row = target.closest("[id^='folder-row-']");
  if (row && row.getAttribute("aria-selected") !== "true") {
    select(Number(row.id.slice("folder-row-".length)));
  }
}

/** Opens above the list of the folder page. */
export function FolderMenu() {
  const [at, setAt] = useState<OpenedAt | null>(null);
  useEffect(() => {
    const onContextMenu = (event: MouseEvent) => {
      const target = event.target as Element;
      const page = target.closest("[data-scroll-area]");
      if (!openedFolder() || event.defaultPrevented) return;
      if (!page || target.closest("input, textarea") || !document.querySelector(ROW_LIST)) return;
      event.preventDefault();
      if (event.button === 2 && event.shiftKey) {
        selectUnder(target);
        showWindows({ x: event.clientX, y: event.clientY });
        return;
      }
      // From the keyboard, the event has no place of its own.
      if (event.button !== 2) return setAt(placeOfCurrent());
      selectUnder(target);
      setAt({ x: event.clientX, y: event.clientY, byKey: false });
    };
    addEventListener("contextmenu", onContextMenu);
    return () => removeEventListener("contextmenu", onContextMenu);
  }, []);
  if (!at) return null;
  // Another place is another menu. The one before may still be on its way out.
  const close = () => setAt((shown) => (shown === at ? null : shown));
  return <FolderEntries key={`${at.x},${at.y}`} at={at} onClose={close} />;
}
