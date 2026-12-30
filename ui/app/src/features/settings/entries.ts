import type { SettingsEntry } from "../../core/feature";
import { useSettings } from "../../core/settings";

/**
 * What the search finds, for rows made with `SettingRow` and the like: their names, such as
 * `settings.appearance.language`, lead to the title and the explanation.
 */
export const settingsEntries = (names: readonly string[]): readonly SettingsEntry[] =>
  names.map((id) => ({ id, label: `${id}.title`, description: `${id}.description` }));

/** Whether the feature that uses a setting is there. A setting without effect is not shown. */
export const hasSetting = (key: string): boolean => useSettings.getState()[key] !== undefined;

/** Settings that belong to other features, and what they are called there. */
export const elsewhere = {
  "settings.appearance.density": "folder.density",
  "settings.appearance.textSize": "frame.textSize",
  "settings.appearance.folderIcons": "folder.folderIcons",
} as const;

export const appearanceEntries: readonly SettingsEntry[] = settingsEntries([
  "settings.appearance.theme",
  "settings.appearance.language",
  "settings.appearance.density",
  "settings.appearance.textSize",
  "settings.appearance.folderIcons",
  "settings.appearance.reduceMotion",
]).map((entry) => {
  const key = (elsewhere as Record<string, string>)[entry.id];
  return key ? { ...entry, shown: () => hasSetting(key) } : entry;
});
