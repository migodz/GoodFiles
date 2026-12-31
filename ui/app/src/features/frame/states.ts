import type { ScreenState } from "../../core/feature";

export default [
  { name: "frame-controls", query: { sheet: "controls" }, shows: { role: "main" } },
  { name: "frame-menu-controls", query: { sheet: "menus" }, shows: { role: "main" } },
  { name: "frame-menus", query: { sheet: "menus", state: "open" }, shows: { role: "menu" } },
  ...["form", "danger", "long"].map((state) => ({
    name: `frame-dialog-${state}`,
    query: { sheet: "dialogs", state },
    shows: { role: "dialog" },
  })),
  {
    name: "frame-notices",
    query: { sheet: "dialogs", state: "notices" },
    shows: { role: "alert" },
  },
] satisfies ScreenState[];
