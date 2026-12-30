import { ArrowSquareOut, Copy, FolderOpen, LinkSimple, Plus, Tag, X } from "@phosphor-icons/react";
import { type CommandSpec, defineFeature } from "../../core/feature";
import { navigate, useNavigation } from "../../core/navigation";
import { followTags } from "../../core/tags";
import { countSelected, watch } from "../operations/selected";
import {
  copyFiles,
  copyPaths,
  countSelected as countTagged,
  openLocation,
  openSelected,
  removeTag,
  useTagItems,
} from "./items/store";
import { TagPage } from "./items/tag-page";
import { askForNewTag } from "./new-tag-dialog";
import { OpenedTagMenu, openTagMenu } from "./tag-menu";
import { TagsPage } from "./tags-page";

/** For what is selected among the items of a tag. */
const forItems = (
  commands: Omit<Extract<CommandSpec, { watch: unknown }>, "watch" | "enabled">[],
) =>
  commands.map((command) => ({
    within: "noText" as const,
    ...command,
    watch: [useTagItems, useNavigation],
    enabled: () => countTagged() > 0,
  }));

export default defineFeature({
  id: "tags",
  setup: followTags,
  slots: { overlay: OpenedTagMenu },
  pages: { tag: TagPage, tags: TagsPage },
  commands: [
    { id: "tags.manage", icon: Tag, run: () => navigate.to({ kind: "tags" }) },
    {
      id: "tags.assign",
      icon: Tag,
      watch: [...watch, useTagItems],
      enabled: () => countSelected() > 0 || countTagged() > 0,
      run: openTagMenu,
    },
    ...forItems([
      { id: "tags.openItem", icon: ArrowSquareOut, run: openSelected },
      { id: "tags.openLocation", icon: FolderOpen, run: openLocation },
      { id: "tags.copy", icon: Copy, shortcuts: ["Ctrl+C"], run: copyFiles },
      { id: "tags.copyPath", icon: LinkSimple, shortcuts: ["Ctrl+Shift+C"], run: copyPaths },
      { id: "tags.removeThis", icon: X, run: removeTag },
    ]),
    {
      id: "tags.new",
      icon: Plus,
      run: async () => {
        await askForNewTag();
      },
    },
  ],
});
