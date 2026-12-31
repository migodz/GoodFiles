import { locales } from "@goodfiles/i18n";
import type { SettingsEntry } from "../../core/feature";
import { useSettings } from "../../core/settings";

/**
 * What the search finds, for rows made with `SettingRow` and the like: their names, such as
 * `settings.appearance.language`, lead to the title and the explanation. `groups` are the titles
 * given to `SettingsGroup`.
 */
export const settingsEntries = (
  names: readonly string[],
  groups: readonly string[] = [],
): readonly SettingsEntry[] => [
  ...names.map((id) => ({ id, label: `${id}.title`, description: `${id}.description` })),
  ...groups.map((id) => ({ id, label: id })),
];

/** Whether the feature that uses a setting is there. A setting without effect is not shown. */
export const hasSetting = (key: string): boolean => useSettings.getState()[key] !== undefined;

/** Settings that belong to other features, and what they are called there. */
export const elsewhere = {
  "settings.appearance.density": "folder.density",
  "settings.appearance.textSize": "frame.textSize",
  "settings.appearance.folderIcons": "folder.folderIcons",
} as const;

/** What can be chosen, each with the message `<name>.<value>`. */
export const choices = {
  "settings.appearance.theme": ["light", "dark", "system"],
  "settings.appearance.language": ["system", ...locales],
  "settings.appearance.density": ["comfortable", "standard", "compact"],
  "settings.appearance.folderIcons": ["contents", "plain"],
} as const;

/** Not "on" and "off", which would find every switch. */
const findable: Record<string, readonly string[]> = {
  ...choices,
  "settings.appearance.reduceMotion": ["system"],
};

export const appearanceEntries: readonly SettingsEntry[] = settingsEntries([
  "settings.appearance.theme",
  "settings.appearance.language",
  "settings.appearance.density",
  "settings.appearance.textSize",
  "settings.appearance.folderIcons",
  "settings.appearance.reduceMotion",
]).map((entry) => {
  const key = (elsewhere as Record<string, string>)[entry.id];
  const values = findable[entry.id] ?? [];
  return {
    ...entry,
    choices: values.map((value) => `${entry.id}.${value}`),
    ...(key && { shown: () => hasSetting(key) }),
  };
});
