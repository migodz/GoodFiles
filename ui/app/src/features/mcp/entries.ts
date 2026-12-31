import type { SettingsEntry } from "../../core/feature";
import { settingsEntries } from "../settings/entries";

/** Where the page about privacy leads to: the entry `apps` of the page `settings.mcp`. */
export const APPS = "settings.mcp.apps";

/** Tools that applications are offered, with what they do and whether they change anything. */
export const tools = [
  { name: "search_files", text: "mcp.toolSearch", changes: false },
  { name: "read_preview", text: "mcp.toolPreview", changes: false },
  { name: "rename_files", text: "mcp.toolRename", changes: true },
  { name: "move_files", text: "mcp.toolMove", changes: true },
] as const;

export const settingsEntriesOfMcp: readonly SettingsEntry[] = [
  ...settingsEntries(["mcp.enable"], ["mcp.sectionCommand"]),
  { id: APPS, label: "mcp.sectionApps" },
  ...settingsEntries([], ["mcp.sectionTools"]).map((entry) => ({
    ...entry,
    description: "mcp.toolsDescription",
    choices: tools.map(({ text }) => text),
  })),
];
