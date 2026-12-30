// The menu of the right mouse button for files and for the folder itself.
import { Menu, type MenuAction, type MenuEntry } from "@goodfiles/kit";
import { AppWindow, PuzzlePiece, Tag } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { commandEntry, tidyEntries } from "../../core/command-items";
import { findCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { select } from "../folder/store";
import { TagPicker } from "../tags/tag-picker";
import { paste } from "./actions";
import { useClipboard } from "./clipboard";
import { useNewEntries } from "./new-button";
import { useOtherApps } from "./other-apps";
import { type OpenedAt, placeOfCurrent, ROW_LIST } from "./place";
import {
  canWrite,
  countSelected,
  openedFolder,
  selectedEntries,
  selectedKinds,
  selectedPaths,
  selectedRefs,
} from "./selected";
import { showSystemMenu } from "./system";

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
        void showSystemMenu({ x: event.clientX, y: event.clientY }).catch(showError);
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
  return <Opened key={`${at.x},${at.y}`} at={at} onClose={close} />;
}

function Opened({ at, onClose }: { at: OpenedAt; onClose: () => void }) {
  return countSelected() > 0 ? (
    <ItemsMenu at={at} onClose={onClose} />
  ) : (
    <SpaceMenu at={at} onClose={onClose} />
  );
}

interface Props {
  at: OpenedAt;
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
  // There can be 100,000 of them, so they are only collected for what needs them.
  const paths = useRef<readonly string[]>(undefined);
  // Only the host knows them in a library, for example.
  const [isVirtual] = useState(() => openedFolder()?.isVirtual === true);
  const [found, setFound] = useState<readonly string[] | null>(null);
  useEffect(() => {
    if (isVirtual) selectedPaths().then(setFound, () => setFound([]));
  }, [isVirtual]);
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
    maybe("operations.openInNewWindow"),
    maybe("operations.runAsAdmin"),
    maybe("operations.runAsUser"),
    maybe("operations.mount"),
    maybe("operations.installFont"),
    !hasFolder && {
      id: "openWith",
      label: t("operations.openWith"),
      icon: AppWindow,
      items: apps,
    },
    maybe("operations.showTarget"),
    "divider",
    command("operations.cut"),
    command("operations.copy"),
    folder !== null && {
      ...command("operations.paste", { icon: BLANK, disabled: files === 0 || !canWrite() }),
      onSelect: () => void paste(folder.path).catch(showError),
    },
    command(count > 1 ? "rename.open" : "operations.rename"),
    command("operations.moveTo"),
    command("operations.copyTo"),
    count > 1 && maybe("operations.newFolderWithSelection"),
    "divider",
    {
      id: "tags",
      label: t("tags.tags"),
      icon: Tag,
      disabled: isVirtual && !found?.length,
      panel: (panel) => {
        paths.current ??= found ?? selectedEntries().map(({ path }) => path);
        return <TagPicker paths={paths.current} {...panel} />;
      },
    },
    archives ? maybe("operations.extractHere") : maybe("operations.compress"),
    maybe("operations.extractTo", { icon: BLANK }),
    maybe("operations.share"),
    maybe("operations.pinToStart"),
    maybe("operations.pinToTaskbar"),
    maybe("operations.setAsWallpaper", { icon: BLANK }),
    maybe("operations.print", { icon: BLANK }),
    "divider",
    command("operations.copyPath"),
    maybe("operations.changeTarget"),
    command("properties.open"),
    folder !== null && maybe("operations.openInTerminal", { icon: BLANK }),
    { id: "otherApps", label: t("operations.otherApps"), icon: PuzzlePiece, items: verbs },
    command("operations.showSystemMenu", {
      onSelect: () => void showSystemMenu(at).catch(showError),
    }),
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
    blank("folder.invertSelection"),
    blank("folder.refresh"),
    "divider",
    blank("operations.openInTerminal"),
    blank("operations.copyPath"),
    blank("properties.open"),
    {
      ...commandEntry("operations.showSystemMenu", t),
      onSelect: () => void showSystemMenu(at).catch(showError),
    },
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
