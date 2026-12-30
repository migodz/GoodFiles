import { Plus, Tag } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { navigate } from "../../core/navigation";
import { followTags } from "../../core/tags";
import { countSelected, watch } from "../operations/selected";
import { askForNewTag } from "./new-tag-dialog";
import { OpenedTagMenu, openTagMenu } from "./tag-menu";
import { TagsPage } from "./tags-page";

export default defineFeature({
  id: "tags",
  setup: followTags,
  slots: { overlay: OpenedTagMenu },
  pages: { tags: TagsPage },
  commands: [
    { id: "tags.manage", icon: Tag, run: () => navigate.to({ kind: "tags" }) },
    {
      id: "tags.assign",
      icon: Tag,
      watch,
      enabled: () => countSelected() > 0,
      run: openTagMenu,
    },
    {
      id: "tags.new",
      icon: Plus,
      run: async () => {
        await askForNewTag();
      },
    },
  ],
});
