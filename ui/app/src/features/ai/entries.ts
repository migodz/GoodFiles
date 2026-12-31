import type { SettingsEntry } from "../../core/feature";
import { settingsEntries } from "../settings/entries";

/** What AI can be given to read. Each is the key of a setting and names its messages. */
export const reads = ["ai.readNames", "ai.readContents", "ai.readImages"] as const;

export const permissions = ["allow", "ask", "deny"] as const;

/** The settings below the title of a group, which finds them as well. */
const group = (title: string, names: readonly string[], choices: readonly string[] = []) =>
  settingsEntries(names).map((entry): SettingsEntry => ({ ...entry, group: title, choices }));

export const settingsEntriesOfAi: readonly SettingsEntry[] = [
  ...settingsEntries(["ai.enable"]),
  ...settingsEntries([], ["ai.sectionModel"]).map((entry) => ({
    ...entry,
    choices: ["ai.local.title", "ai.cloud.title"],
  })),
  ...group(
    "ai.sectionRead",
    reads,
    permissions.map((value) => `ai.permission.${value}`),
  ),
  ...group("ai.sectionChange", ["ai.changeFiles", "ai.deleteFiles"]),
];
