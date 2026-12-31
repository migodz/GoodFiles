import { type CommandSpec, defineFeature } from "../../core/feature";
import { later, laterIcons, laterRun } from "../../core/later";
import { navigate, useNavigation } from "../../core/navigation";
import { followTags } from "../../core/tags";
import { type Moment, moment } from "../operations/attention";
import { chosen, countSelected, watch } from "../operations/selected";
import { countSelected as countTagged, type Tagged, tagged, useTagItems } from "./items/state";
import { Overlay } from "./overlay";
import type { ForMenu } from "./tag-menu";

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
      run: laterRun<ForMenu>(
        () => import("./tag-menu").then((m) => m.openTagMenu),
        () => ({ of: chosen(), tagged: tagged().items }),
      ),
    },
    ...forItems([
      {
        id: "tags.openItem",
        icon: icon("ArrowSquareOut"),
        run: laterRun<Tagged>(() => items().then((m) => m.openSelected), tagged),
      },
      {
        id: "tags.openLocation",
        icon: icon("FolderOpen"),
        run: laterRun<Tagged>(() => items().then((m) => m.openLocation), tagged),
      },
      {
        id: "tags.copy",
        icon: icon("Copy"),
        shortcuts: ["Ctrl+C"],
        run: laterRun<Tagged>(() => items().then((m) => m.copyFiles), tagged),
      },
      {
        id: "tags.copyPath",
        icon: icon("LinkSimple"),
        shortcuts: ["Ctrl+Shift+C"],
        run: laterRun<Tagged>(() => items().then((m) => m.copyPaths), tagged),
      },
      {
        id: "tags.removeThis",
        icon: icon("X"),
        run: laterRun<Tagged>(() => items().then((m) => m.removeTag), tagged),
      },
    ]),
    {
      id: "tags.new",
      icon: icon("Plus"),
      run: laterRun<Moment>(() => import("./new-tag-dialog").then((m) => m.createNewTag), moment),
    },
  ],
});
