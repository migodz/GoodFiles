import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

export default [
  { name: "folder", query: folder, shows: { role: "grid" } },
  {
    name: "folder-views",
    query: { ...folder, state: "views" },
    shows: { role: "toolbar" },
  },
  {
    name: "folder-empty",
    query: { ...folder, state: "empty" },
    shows: { message: "folder.empty" },
  },
  {
    name: "folder-opening",
    query: { ...folder, state: "opening" },
    shows: { message: "folder.opening" },
  },
  {
    name: "folder-loading",
    query: { ...folder, state: "loading" },
    shows: { role: "grid", message: "folder.loading" },
  },
  {
    name: "folder-interrupted",
    query: { ...folder, state: "interrupted" },
    shows: { role: "alert", message: "folder.interruptedHint" },
  },
  {
    name: "folder-stopped",
    query: { ...folder, state: "stopped" },
    shows: { role: "alert", message: "folder.cancelled" },
  },
  { name: "folder-error", query: { ...folder, state: "error" }, shows: { role: "alert" } },
] satisfies ScreenState[];
