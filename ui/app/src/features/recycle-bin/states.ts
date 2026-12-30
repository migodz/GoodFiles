import type { ScreenState } from "../../core/feature";

const state = (name: string, message: string): ScreenState => ({
  name: `recycle-bin${name && `-${name}`}`,
  query: { page: "recycleBin", state: name },
  shows: { message },
});

export default [
  state("", "recycle-bin.originalFolderMissing"),
  state("selection", "recycle-bin.totalSize"),
  state("empty", "recycle-bin.empty"),
  state("full", "recycle-bin.nearlyFull"),
  {
    name: "recycle-bin-empty-confirm",
    query: { page: "recycleBin", state: "emptying" },
    shows: { role: "dialog", message: "recycle-bin.emptyTitle" },
  },
] satisfies ScreenState[];
