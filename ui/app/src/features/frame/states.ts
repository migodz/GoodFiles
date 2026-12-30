import type { ScreenState } from "../../core/feature";

export default [
  { name: "frame-controls", query: { sheet: "controls" }, shows: { role: "main" } },
  { name: "frame-menu-controls", query: { sheet: "menus" }, shows: { role: "main" } },
  { name: "frame-menus", query: { sheet: "menus", state: "open" }, shows: { role: "menu" } },
] satisfies ScreenState[];
