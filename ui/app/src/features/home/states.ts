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
] satisfies ScreenState[];
