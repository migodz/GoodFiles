// The menu of the right mouse button for files and for the folder itself.
import { Menu, type MenuAction, type MenuEntry } from "@goodfiles/kit";
import { AppWindow, PuzzlePiece } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { commandEntry, tidyEntries } from "../../core/command-items";
import { findCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { select, useFolder } from "../folder/store";
import { paste } from "./actions";
import { useClipboard } from "./clipboard";
import { useNewEntries } from "./new-button";
import { useOtherApps } from "./other-apps";
import {
  countSelected,
  openedFolder,
  selectedEntries,
  selectedKinds,
  selectedRefs,
} from "./selected";

interface Opened {
  x: number;
  y: number;
  byKey: boolean;
}

/** Opens above the list of the folder page. */
export function FolderMenu() {
  const [at, setAt] = useState<Opened | null>(null);
  useEffect(() => {
    const onContextMenu = (event: MouseEvent) => {
      const target = event.target as Element;
      const page = target.closest("[data-scroll-area]");
      if (!openedFolder() || event.defaultPrevented) return;
      if (!page || target.closest("input, textarea") || !document.querySelector(ROW_LIST)) return;
      event.preventDefault();
      // From the keyboard, the event has no place of its own.
      if (event.button !== 2) return setAt(placeOfCurrent());
      const row = target.closest<HTMLElement>("[id^='folder-row-']");
      if (row) {
        const index = Number(row.id.slice("folder-row-".length));
        if (row.getAttribute("aria-selected") !== "true") select(index);
      }
      setAt({ x: event.clientX, y: event.clientY, byKey: false });
    };
    addEventListener("contextmenu", onContextMenu);
    return () => removeEventListener("contextmenu", onContextMenu);
  }, []);
  if (!at) return null;
  // Another place is another menu. The one before may still be on its way out.
  const close = () => setAt((shown) => (shown === at ? null : shown));
  return <Opened key={`${at.x},${at.y}`} at={at} onClose={close} />;
}

const ROW_LIST = "[role='grid'][data-page-focus]";

function placeOfCurrent(): Opened {
  const { current, selection } = useFolder.getState();
  const row = document.getElementById(`folder-row-${current}`)?.getBoundingClientRect();
  const list = document.querySelector(ROW_LIST)?.getBoundingClientRect();
  if (selection.size > 0 && row) return { x: row.left + 10, y: row.bottom, byKey: true };
  return { x: (list?.left ?? 0) + 10, y: Math.max(list?.top ?? 0, 0) + 40, byKey: true };
}

function Opened({ at, onClose }: { at: Opened; onClose: () => void }) {
  return countSelected() > 0 ? (
    <ItemsMenu at={at} onClose={onClose} />
  ) : (
    <SpaceMenu at={at} onClose={onClose} />
  );
}

interface Props {
  at: Opened;
  onClose: () => void;
}

/** Keeps its place in the menu, without an icon. */
const BLANK = <span />;

function ItemsMenu({ at, onClose }: Props) {
  const { t } = useText();
  // As it was when the menu opened. Commands read for themselves what is selected.
  const [{ count, kinds, first }] = useState(() => ({
    count: countSelected(),
    kinds: selectedKinds(),
    first: selectedEntries(1)[0],
  }));
  const hasFolder = kinds.has("folder");
  const { verbs, apps } = useOtherApps(selectedRefs, !hasFolder);
  const files = useClipboard((state) => state.paths.length);
  const command = (id: string, change?: Partial<MenuAction>) => commandEntry(id, t, change);
  /** Only while it can be used. */
  const maybe = (id: string, change?: Partial<MenuAction>) =>
    findCommand(id)?.enabled?.() !== false && command(id, change);
  const folder = count === 1 && first?.kind === "folder" ? first : null;
  const archives = kinds.size === 1 && kinds.has("archive");

  const entries: (MenuEntry | false)[] = [
    command("operations.open", { shortcut: "Enter" }),
    maybe("operations.openInNewTab"),
    maybe("operations.runAsAdmin"),
    !hasFolder && {
      id: "openWith",
      label: t("operations.openWith"),
      icon: AppWindow,
      items: apps,
    },
    "divider",
    command("operations.cut"),
    command("operations.copy"),
    folder !== null && {
      ...command("operations.paste", { icon: BLANK, disabled: files === 0 }),
      onSelect: () => void paste(folder.path),
    },
    count > 1 && command("rename.open"),
    command("operations.moveTo"),
    command("operations.copyTo"),
    count > 1 && maybe("operations.newFolderWithSelection"),
    "divider",
    archives ? maybe("operations.extractHere") : maybe("operations.compress"),
    maybe("operations.share"),
    "divider",
    command("operations.copyPath"),
    { id: "otherApps", label: t("operations.otherApps"), icon: PuzzlePiece, items: verbs },
    "divider",
    command("operations.recycle", { label: t("operations.delete"), danger: true }),
  ];
  return (
    <Menu
      label={count === 1 && first ? first.name : t("operations.selected", { count })}
      entries={tidyEntries(entries)}
      anchor={at}
      start={at.byKey ? "first" : undefined}
      onClose={onClose}
    />
  );
}

function SpaceMenu({ at, onClose }: Props) {
  const { t } = useText();
  const created = useNewEntries();
  const blank = (id: string) => commandEntry(id, t, { icon: BLANK });
  const writable = openedFolder()?.canWrite === true;
  const canPaste = useClipboard((state) => state.paths.length > 0);
  const entries: (MenuEntry | false)[] = [
    {
      id: "new",
      label: t("operations.new"),
      icon: BLANK,
      disabled: !writable,
      items: created,
    },
    blank("operations.paste"),
    writable && canPaste && blank("operations.pasteShortcut"),
    "divider",
    blank("folder.selectAll"),
    blank("folder.refresh"),
    "divider",
    blank("operations.copyPath"),
  ];
  return (
    <Menu
      label={openedFolder()?.path ?? ""}
      entries={tidyEntries(entries)}
      anchor={at}
      start={at.byKey ? "first" : undefined}
      onClose={onClose}
    />
  );
}
