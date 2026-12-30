import type { ScreenState } from "../../core/feature";

const state = (name: string, message: string): ScreenState => ({
  name: `rename${name && `-${name}`}`,
  query: { page: "folder", path: "D:\\工作\\秋季画册项目\\样片", state: `rename${name}` },
  shows: { role: "listbox", message },
});

export default [
  state("", "rename.changeCase"),
  state("problems", "rename.duplicate"),
  state("options", "rename.removeChars"),
] satisfies ScreenState[];
