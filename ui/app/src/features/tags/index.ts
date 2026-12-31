import { type CommandSpec, defineFeature } from "../../core/feature";
import { later, laterIcons, laterRun } from "../../core/later";
import { navigate, useNavigation } from "../../core/navigation";
import { followTags } from "../../core/tags";
import { countSelected, watch } from "../operations/selected";
import { countSelected as countTagged, useTagItems } from "./items/state";
import { Overlay } from "./overlay";

const icon = laterIcons(() => import("./icons"));

const items = () => import("./items/store");
const TagPage = later(() => import("./items/tag-page").then((m) => m.TagPage));
const TagsPage = later(() => import("./tags-page").then((m) => m.TagsPage));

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
  slots: { overlay: Overlay },
  pages: { tag: TagPage, tags: TagsPage },
  commands: [
    { id: "tags.manage", icon: icon("Tag"), run: () => navigate.to({ kind: "tags" }) },
    {
      id: "tags.assign",
      icon: icon("Tag"),
      watch: [...watch, useTagItems],
      enabled: () => countSelected() > 0 || countTagged() > 0,
      run: laterRun(() => import("./tag-menu").then((m) => m.openTagMenu)),
    },
    ...forItems([
      {
        id: "tags.openItem",
        icon: icon("ArrowSquareOut"),
        run: laterRun(() => items().then((m) => m.openSelected)),
      },
      {
        id: "tags.openLocation",
        icon: icon("FolderOpen"),
        run: laterRun(() => items().then((m) => m.openLocation)),
      },
      {
        id: "tags.copy",
        icon: icon("Copy"),
        shortcuts: ["Ctrl+C"],
        run: laterRun(() => items().then((m) => m.copyFiles)),
      },
      {
        id: "tags.copyPath",
        icon: icon("LinkSimple"),
        shortcuts: ["Ctrl+Shift+C"],
        run: laterRun(() => items().then((m) => m.copyPaths)),
      },
      {
        id: "tags.removeThis",
        icon: icon("X"),
        run: laterRun(() => items().then((m) => m.removeTag)),
      },
    ]),
    {
      id: "tags.new",
      icon: icon("Plus"),
      run: laterRun(() => import("./new-tag-dialog").then((m) => m.createNewTag)),
    },
  ],
});
