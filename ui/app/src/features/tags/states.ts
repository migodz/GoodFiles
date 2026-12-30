import type { ScreenState } from "../../core/feature";

const state = (name: string, shows: ScreenState["shows"]): ScreenState => ({
  name,
  query: { page: "tags", state: name },
  shows,
});

export default [
  state("tags", { message: "tags.recentItems" }),
  state("tags-empty", { message: "tags.emptyTitle" }),
  state("tags-single", { message: "tags.recentItems" }),
  state("tags-new", { role: "dialog", message: "tags.command.new" }),
  ...["tag", "tag-away"].map((name) => ({
    name,
    query: { page: "tag", tag: "review", state: name },
    shows: { message: "tags.viewGallery" },
  })),
  {
    name: "tag-empty",
    query: { page: "tag", tag: "again" },
    shows: { message: "tags.noItems" },
  },
  state("tags-merge", { role: "dialog", message: "tags.mergeConfirm" }),
] satisfies ScreenState[];
