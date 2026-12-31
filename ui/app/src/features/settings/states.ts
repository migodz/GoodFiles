import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

export default [
  {
    name: "settings-appearance",
    query: { ...folder, settings: "settings.appearance", state: "every-setting" },
    shows: { role: "radiogroup", message: "settings.appearance.theme.title" },
  },
] satisfies ScreenState[];
