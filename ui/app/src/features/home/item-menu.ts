// The menu of a file or folder that stands outside of its own folder. Entries of other modules
// act on the open folder, so none of them belongs here.
import type { Translator } from "@goodfiles/i18n";
import type { MenuEntry } from "@goodfiles/kit";
import { ArrowSquareOut, FolderSimple, MagnifyingGlass, Tabs } from "@phosphor-icons/react";
import { findCommand } from "../../core/commands";
import { folderName } from "../../core/navigation";
import { showError } from "../../core/notice";
import { openCommandBar } from "../command-bar/store";
import { details } from "./answers";
import { type Item, openInNewTab, openItems, openLocation } from "./open";

export const isMissing = ({ path }: Item): boolean =>
  details.answers.getState()[path]?.state === "missing";

export function itemEntries(items: readonly Item[], t: Translator["t"]): (MenuEntry | false)[] {
  const [only] = items;
  const single = items.length === 1 ? only : undefined;
  if (single && isMissing(single)) {
    return [
      findCommand("search.open") !== undefined && {
        id: "find",
        label: t("home.find"),
        icon: MagnifyingGlass,
        onSelect: () => openCommandBar({ text: folderName(single.path) }),
      },
    ];
  }
  const there = items.filter((item) => !isMissing(item));
  return [
    {
      id: "open",
      label: t("home.openItem"),
      icon: ArrowSquareOut,
      shortcut: "Enter",
      disabled: there.length === 0,
      onSelect: () => void openItems(there).catch(showError),
    },
    single?.folder === true && {
      id: "newTab",
      label: t("home.openInNewTab"),
      icon: Tabs,
      onSelect: () => openInNewTab(single.path),
    },
    single?.folder === false && {
      id: "location",
      label: t("home.openLocation"),
      icon: FolderSimple,
      onSelect: () => openLocation(single.path),
    },
  ];
}
