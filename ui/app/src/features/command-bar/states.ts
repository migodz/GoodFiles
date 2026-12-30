import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

export default [
  {
    name: "command-bar",
    query: { ...folder, bar: "" },
    shows: { role: "dialog", message: "command-bar.group.recent" },
  },
  {
    name: "command-bar-pinyin",
    query: { ...folder, bar: "xmjh" },
    shows: { role: "dialog", message: "command-bar.group.pinyin" },
  },
  {
    name: "command-bar-command",
    query: { ...folder, bar: "b" },
    shows: { role: "dialog", message: "command-bar.group.commands" },
  },
  {
    name: "command-bar-empty",
    query: { ...folder, bar: "htzx" },
    shows: { role: "dialog", message: "command-bar.emptyScopeAll" },
  },
  {
    name: "command-bar-empty-folder",
    query: { ...folder, bar: "htzx", within: "D:\\工作\\秋季画册项目" },
    shows: { role: "dialog", message: "command-bar.action.searchAll" },
  },
  {
    name: "command-bar-contents",
    query: { ...folder, bar: "纸张", contents: "" },
    shows: { role: "dialog", message: "command-bar.group.contents" },
  },
  {
    name: "command-bar-contents-start",
    query: { ...folder, bar: "", contents: "" },
    shows: { role: "dialog", message: "command-bar.group.history" },
  },
  {
    name: "command-bar-failed",
    query: { ...folder, bar: "xmjh", state: "search-fails" },
    shows: { role: "dialog", message: "command-bar.failedTitle" },
  },
  {
    name: "command-bar-incomplete",
    query: { ...folder, bar: "b", state: "search-fails" },
    shows: { role: "dialog", message: "command-bar.stoppedEarly" },
  },
  {
    name: "command-bar-searching",
    query: { ...folder, bar: "xmjh", state: "search-slow" },
    shows: { role: "dialog", message: "command-bar.searching" },
  },
  {
    name: "command-bar-first-use",
    query: { ...folder, bar: "", state: "nothing-yet" },
    shows: { role: "dialog", message: "command-bar.hint" },
  },
] satisfies ScreenState[];
