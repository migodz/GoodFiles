import type { ScreenState } from "../../core/feature";

const recent = { page: "recent" };

export default [
  { name: "recent", query: recent, shows: { role: "grid", message: "recent.yesterday" } },
  {
    name: "recent-empty",
    query: { ...recent, state: "nothing-yet" },
    shows: { message: "recent.empty" },
  },
  {
    name: "recent-off",
    query: { ...recent, state: "recent-off" },
    shows: { message: "recent.off" },
  },
  {
    name: "recent-clear",
    query: { ...recent, state: "clearing" },
    shows: { role: "dialog", message: "recent.clearTitle" },
  },
] satisfies ScreenState[];
