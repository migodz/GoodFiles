import type { ScreenState } from "../../core/feature";

const state = (name: string, message: string): ScreenState => ({
  name: `recycle-bin${name && `-${name}`}`,
  query: { page: "recycleBin", state: name },
  shows: { message },
});

export default [
  state("", "operations.yesterdayAt"),
  state("selection", "recycle-bin.command.restoreTo"),
  state("empty", "recycle-bin.empty"),
  state("full", "recycle-bin.nearlyFull"),
  {
    name: "recycle-bin-empty-confirm",
    query: { page: "recycleBin", state: "emptying" },
    shows: { role: "dialog", message: "recycle-bin.emptyTitle" },
  },
] satisfies ScreenState[];
