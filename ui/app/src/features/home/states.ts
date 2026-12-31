import type { ScreenState } from "../../core/feature";

const home = { page: "home" };

export default [
  { name: "home", query: home, shows: { message: "home.locations" } },
  {
    name: "home-empty",
    query: { ...home, state: "nothing-yet" },
    shows: { message: "home.recentEmpty" },
  },
  {
    name: "home-recent-off",
    query: { ...home, state: "recent-off" },
    shows: { message: "home.recentOff" },
  },
  {
    name: "home-loading",
    query: { ...home, state: "library-loading" },
    shows: { message: "home.folders" },
  },
  {
    name: "home-failed",
    query: { ...home, state: "library-missing" },
    shows: { message: "home.foldersFailed" },
  },
  {
    name: "home-folders-away",
    query: { ...home, state: "folders-away" },
    shows: { message: "home.locations" },
  },
] satisfies ScreenState[];
