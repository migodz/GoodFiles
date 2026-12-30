// Every state that is photographed for review. Add an entry with each new screen.
export interface State {
  name: string;
  /** Address parameters, see src/core/params.ts. */
  query: Record<string, string>;
}

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

export const states: readonly State[] = [
  { name: "folder", query: folder },
  { name: "folder-empty", query: { ...folder, state: "empty" } },
  { name: "folder-loading", query: { ...folder, state: "loading" } },
  { name: "folder-error", query: { ...folder, state: "error" } },
];
