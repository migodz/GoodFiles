// What can be done with one tag, for its menu.
import type { Tag } from "@goodfiles/contracts";
import { type MenuEntry, TagDot } from "@goodfiles/kit";
import {
  ArrowSquareOut,
  ArrowsMerge,
  Eye,
  EyeSlash,
  Palette,
  PencilSimple,
  Trash,
} from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import { navigate } from "../../core/navigation";
import { showError } from "../../core/notice";
import { useTags } from "../../core/tags";
import { askToMerge } from "./merge-dialog";
import { COLORS } from "./names";
import { changeTag, deleteTag, useOf } from "./store";

export function useTagEntries(tag: Tag, rename: () => void): MenuEntry[] {
  const { t } = useText();
  const { items } = useOf(tag.id);
  const single = useTags(({ tags }) => tags.length < 2);
  return [
    {
      id: "open",
      label: t("tags.openItems"),
      icon: ArrowSquareOut,
      shortcut: "Enter",
      onSelect: () => navigate.to({ kind: "tag", tag: tag.id }),
    },
    { id: "rename", label: t("tags.rename"), icon: PencilSimple, shortcut: "F2", onSelect: rename },
    {
      id: "color",
      label: t("tags.changeColor"),
      icon: Palette,
      items: COLORS.map(({ color, label }) => ({
        id: color,
        label: t(label),
        icon: <TagDot color={color} />,
        checked: color === tag.color,
        onSelect: () => changeTag(tag.id, { color }),
      })),
    },
    {
      id: "sidebar",
      label: t(tag.sidebar ? "tags.hideFromSidebar" : "tags.showInSidebar"),
      icon: tag.sidebar ? EyeSlash : Eye,
      onSelect: () => changeTag(tag.id, { sidebar: !tag.sidebar }),
    },
    {
      id: "merge",
      label: t("tags.merge"),
      icon: ArrowsMerge,
      disabled: single || items === 0,
      onSelect: () => void askToMerge(tag),
    },
    "divider",
    {
      id: "delete",
      label: t("tags.delete"),
      icon: Trash,
      danger: true,
      onSelect: () => void deleteTag(tag).catch(showError),
    },
  ];
}
