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
  {
    name: "recent-failed",
    query: { ...recent, state: "recent-fails" },
    shows: { message: "recent.failed" },
  },
  {
    name: "recent-filtered",
    query: { ...recent, state: "filtered" },
    shows: { message: "recent.last7Days" },
  },
  {
    name: "recent-filter-empty",
    query: { ...recent, state: "filter-without-results" },
    shows: { message: "recent.filterEmpty" },
  },
  {
    name: "recent-selected",
    query: { ...recent, state: "several-selected" },
    shows: { role: "grid", message: "recent.yesterday" },
  },
] satisfies ScreenState[];
