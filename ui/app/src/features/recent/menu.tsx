import { Menu } from "@goodfiles/kit";
import { X } from "@phosphor-icons/react";
import { commandEntry, tidyEntries } from "../../core/command-items";
import { useText } from "../../core/environment";
import { itemEntries } from "../home/item-menu";
import { selectedItems } from "./state";

/** What can be done with the selected files and folders. */
export function RecentMenu(props: { anchor: { x: number; y: number }; onClose: () => void }) {
  const { t } = useText();
  return (
    <Menu
      label={t("recent.title")}
      {...props}
      entries={tidyEntries([
        ...itemEntries(selectedItems(), t),
        "divider",
        commandEntry("recent.forget", t, { label: t("recent.remove"), icon: X }),
      ])}
    />
  );
}
