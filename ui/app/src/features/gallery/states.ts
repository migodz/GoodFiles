import type { ScreenState } from "../../core/feature";

const gallery = (path: string, rest: Record<string, string> = {}) => ({
  page: "folder",
  path,
  view: "gallery",
  ...rest,
});
const PICTURES = "D:\\工作\\秋季画册项目\\样片";

export default [
  { name: "gallery", query: gallery("D:\\工作\\秋季画册项目"), shows: { role: "listbox" } },
  { name: "gallery-rows", query: gallery(PICTURES), shows: { role: "listbox" } },
  {
    name: "gallery-masonry",
    query: gallery(PICTURES, { arrangement: "masonry", selected: "2,5,8" }),
    shows: { role: "listbox" },
  },
  {
    name: "gallery-grid",
    query: gallery(PICTURES, { arrangement: "grid" }),
    shows: { role: "listbox" },
  },
  {
    name: "gallery-broken",
    query: gallery(PICTURES, { state: "broken" }),
    shows: { role: "listbox" },
  },
] satisfies ScreenState[];
