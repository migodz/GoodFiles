import type { ScreenState } from "../../core/feature";

const path = "D:\\工作\\秋季画册项目";

export default [
  {
    name: "context-menu",
    query: { page: "folder", path, state: "context-menu" },
    shows: { role: "menu", message: "operations.otherApps" },
  },
  {
    name: "context-menu-folder",
    query: { page: "folder", path, state: "folder-menu" },
    shows: { role: "menu", message: "folder.command.selectAll" },
  },
] satisfies ScreenState[];
