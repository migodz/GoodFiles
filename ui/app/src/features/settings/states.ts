import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

const every = { ...folder, state: "every-setting" };

export default [
  {
    name: "settings-general",
    query: { ...every, settings: "settings.general" },
    shows: { role: "combobox", message: "settings.general.startup.title" },
  },
  {
    name: "settings-files",
    query: { ...every, settings: "settings.files" },
    shows: { role: "radiogroup", message: "settings.files.defaultView.title" },
  },
  {
    name: "settings-preview",
    query: { ...every, settings: "settings.preview" },
    shows: { role: "radiogroup", message: "settings.preview.space.title" },
  },
  {
    name: "settings-appearance",
    query: { ...every, settings: "settings.appearance" },
    shows: { role: "radiogroup", message: "settings.appearance.theme.title" },
  },
] satisfies ScreenState[];
