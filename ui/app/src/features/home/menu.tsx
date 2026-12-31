import { Menu, type MenuEntry } from "@goodfiles/kit";
import { EyeSlash, X } from "@phosphor-icons/react";
import { tidyEntries } from "../../core/command-items";
import { useText } from "../../core/environment";
import { folderName } from "../../core/navigation";
import { showError } from "../../core/notice";
import { forget } from "./forget";
import { itemEntries } from "./item-menu";
import type { Item } from "./open";
import { isAmong } from "./paths";
import { setFolderShown, useHome } from "./store";

export interface OpenMenu {
  key: string;
  item: Item;
  anchor: { x: number; y: number };
}

/** What can be done with a card. */
export function CardMenu({ menu, onClose }: { menu: OpenMenu; onClose: () => void }) {
  const { t } = useText();
  const { key, item, anchor } = menu;
  const entries = tidyEntries([
    ...itemEntries([item], t),
    "divider",
    key.startsWith("folder:") && {
      id: "hide",
      label: t("home.hideFromHome"),
      icon: EyeSlash,
      onSelect: () => setFolderShown(item.path, false),
    },
    !item.folder && {
      id: "remove",
      label: t("home.removeFromRecent"),
      icon: X,
      onSelect: () => void forget([item.path]).catch(showError),
    },
  ]);
  return <Menu label={folderName(item.path)} anchor={anchor} entries={entries} onClose={onClose} />;
}

interface ManageProps {
  /** Folders that are drawn. */
  shown: readonly string[];
  anchor: Element;
  byKey: boolean;
  onClose: () => void;
}

/** Which folders stand on the page. */
export function ManageMenu({ shown, anchor, byKey, onClose }: ManageProps) {
  const { t } = useText();
  const { folders, hidden } = useHome();
  const candidates = folders ?? [];
  // Each stays at its place in the menu when it is hidden or shown again.
  const listed = [
    ...candidates.filter((path) => isAmong(path, shown) || isAmong(path, hidden)),
    ...hidden.filter((path) => !isAmong(path, candidates)),
  ];
  const title = t("home.manageFrequent");
  const entries: MenuEntry[] = [
    { heading: title },
    ...listed.map((path) => ({
      id: path,
      label: folderName(path),
      several: "box" as const,
      checked: !isAmong(path, hidden),
      onSelect: () => setFolderShown(path, isAmong(path, useHome.getState().hidden)),
    })),
  ];
  return (
    <Menu
      label={title}
      anchor={anchor}
      align="end"
      byKey={byKey}
      entries={entries}
      onClose={onClose}
    />
  );
}
