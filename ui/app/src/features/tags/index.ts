import { Plus, Tag } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { navigate } from "../../core/navigation";
import { followTags } from "../../core/tags";
import { askForNewTag } from "./new-tag-dialog";
import { TagsPage } from "./tags-page";

export default defineFeature({
  id: "tags",
  setup: followTags,
  pages: { tags: TagsPage },
  commands: [
    { id: "tags.manage", icon: Tag, run: () => navigate.to({ kind: "tags" }) },
    {
      id: "tags.new",
      icon: Plus,
      run: async () => {
        await askForNewTag();
      },
    },
  ],
});
