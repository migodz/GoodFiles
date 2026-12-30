import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

export default [
  {
    name: "shortcuts-settings",
    query: { ...folder, state: "every-shortcut", settings: "shortcuts.keyboard" },
    shows: { role: "combobox", message: "shortcuts.sectionFiles" },
  },
  {
    name: "shortcuts-list",
    query: { ...folder, state: "shortcut-list" },
    shows: { role: "dialog", message: "shortcuts.backForward" },
  },
] satisfies ScreenState[];
