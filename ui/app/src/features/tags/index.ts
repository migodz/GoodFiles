import { type CommandSpec, defineFeature } from "../../core/feature";
import { later, laterRun } from "../../core/later";
import { navigate, useNavigation } from "../../core/navigation";
import { followTags } from "../../core/tags";
import { countSelected, watch } from "../operations/selected";
import { countSelected as countTagged, useTagItems } from "./items/state";
import { Overlay } from "./overlay";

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
  icons: () => import("./icons").then((m) => m.icons),
  commands: [
    { id: "tags.manage", run: () => navigate.to({ kind: "tags" }) },
    {
      id: "tags.assign",
      watch: [...watch, useTagItems],
      enabled: () => countSelected() > 0 || countTagged() > 0,
      run: laterRun(() => import("./tag-menu").then((m) => m.openTagMenu)),
    },
    ...forItems([
      {
        id: "tags.openItem",
        run: laterRun(() => items().then((m) => m.openSelected)),
      },
      {
        id: "tags.openLocation",
        run: laterRun(() => items().then((m) => m.openLocation)),
      },
      {
        id: "tags.copy",
        shortcuts: ["Ctrl+C"],
        run: laterRun(() => items().then((m) => m.copyFiles)),
      },
      {
        id: "tags.copyPath",
        shortcuts: ["Ctrl+Shift+C"],
        run: laterRun(() => items().then((m) => m.copyPaths)),
      },
      {
        id: "tags.removeThis",
        run: laterRun(() => items().then((m) => m.removeTag)),
      },
    ]),
    {
      id: "tags.new",
      run: laterRun(() => import("./new-tag-dialog").then((m) => m.createNewTag)),
    },
  ],
});
