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

/** The keys under which the settings of these pages are stored. Most belong to other features. */
export const storedAs = {
  "settings.general.startup": "settings.startWith",
  "settings.general.openFrom": "settings.openFoldersIn",
  "settings.general.lastTab": "frame.lastTab",
  "settings.general.confirmRecycle": "operations.confirmRecycle",
  "settings.general.verifyCopy": "settings.verifyCopies",
  "settings.general.notifyDone": "settings.notifyTransfers",

  "settings.appearance.theme": "settings.theme",
  "settings.appearance.language": "settings.language",
  "settings.appearance.density": "folder.density",
  "settings.appearance.textSize": "frame.textSize",
  "settings.appearance.folderIcons": "folder.folderIcons",
  "settings.appearance.reduceMotion": "settings.reduceMotion",

  "settings.files.defaultView": "folder.defaultView",
  "settings.files.viewByContent": "folder.viewByContent",
  "settings.files.rememberView": "folder.rememberView",
  "settings.files.foldersFirst": "folder.foldersFirst",
  "settings.files.chineseSort": "folder.chineseSort",
  "settings.files.listColumns": "folder.columns",
  "settings.files.extensions": "folder.showExtensions",
  "settings.files.hiddenItems": "folder.showHidden",
  "settings.files.protectedItems": "folder.showSystem",
  "settings.files.dateFormat": "folder.dateFormat",
  "settings.files.checkboxes": "folder.checkboxes",
  "settings.files.singleClick": "folder.singleClick",

  "settings.preview.showPanel": "preview.open",
  "settings.preview.space": "preview.quickSize",
  "settings.preview.openImages": "preview.openImages",
  "settings.preview.images": "preview.images",
  "settings.preview.documents": "preview.documents",
  "settings.preview.media": "preview.media",
  "settings.preview.code": "preview.code",
  "settings.preview.archives": "preview.archives",
  "settings.preview.fonts": "preview.fonts",
  "settings.preview.autoplay": "preview.autoplay",
  "settings.preview.networkLimit": "preview.networkLimit",
} as const;
export type StoredName = keyof typeof storedAs;

/** What can be chosen, each with the message `<name>.<value>`. */
export const choices = {
  "settings.general.startup": ["lastTabs", "home"],
  "settings.general.openFrom": ["tab", "window"],
  "settings.general.lastTab": ["closeWindow", "openHome"],
  "settings.appearance.theme": ["light", "dark", "system"],
  "settings.appearance.language": ["system", ...locales],
  "settings.appearance.density": ["comfortable", "standard", "compact"],
  "settings.appearance.folderIcons": ["contents", "plain"],
  "settings.files.defaultView": ["list", "gallery", "columns", "timeline"],
  "settings.files.chineseSort": ["pinyin", "strokes"],
  "settings.files.listColumns": ["tags", "modified", "size", "type", "created"],
  "settings.preview.space": ["centered", "fullScreen"],
  "settings.preview.openImages": ["viewer", "defaultApp"],
  "settings.preview.autoplay": ["off", "muted", "on"],
} as const;

/** Not "on" and "off", which would find every switch. */
const findable: Record<string, readonly string[]> = {
  ...choices,
  "settings.appearance.reduceMotion": ["system"],
  "settings.preview.networkLimit": ["none"],
  "settings.preview.cache": ["clear"],
};

/** Title of a group and its settings. Without a title for rows that stand alone. */
interface Group {
  title?: string;
  rows: readonly string[];
}

/** Entries of a page. What needs another feature is left out while that feature is missing. */
function pageEntries(groups: readonly Group[]): readonly SettingsEntry[] {
  const shown = (id: string) => {
    const key = (storedAs as Record<string, string>)[id];
    return !key || hasSetting(key);
  };
  return groups.flatMap(({ title, rows }) => [
    // The settings are found by the title of their group.
    ...(title && !rows.length ? [{ id: title, label: title }] : []),
    ...settingsEntries(rows).map((entry) => ({
      ...entry,
      ...(title && { group: title }),
      choices: (findable[entry.id] ?? []).map((value) => `${entry.id}.${value}`),
      shown: () => shown(entry.id),
    })),
  ]);
}

export const generalEntries = pageEntries([
  {
    title: "settings.general.sectionStartup",
    rows: [
      "settings.general.defaultManager",
      "settings.general.startup",
      "settings.general.background",
      "settings.general.globalShortcut",
    ],
  },
  {
    title: "settings.general.sectionTabs",
    rows: ["settings.general.openFrom", "settings.general.lastTab"],
  },
  {
    title: "settings.general.sectionOperations",
    rows: [
      "settings.general.confirmRecycle",
      "settings.general.verifyCopy",
      "settings.general.notifyDone",
    ],
  },
]);

export const appearanceEntries = pageEntries([
  {
    rows: [
      "settings.appearance.theme",
      "settings.appearance.language",
      "settings.appearance.density",
      "settings.appearance.textSize",
      "settings.appearance.folderIcons",
      "settings.appearance.reduceMotion",
    ],
  },
]);

export const filesEntries = pageEntries([
  {
    rows: [
      "settings.files.defaultView",
      "settings.files.viewByContent",
      "settings.files.rememberView",
    ],
  },
  {
    title: "settings.files.sectionSort",
    rows: ["settings.files.foldersFirst", "settings.files.chineseSort"],
  },
  {
    title: "settings.files.sectionDisplay",
    rows: [
      "settings.files.listColumns",
      "settings.files.extensions",
      "settings.files.hiddenItems",
      "settings.files.protectedItems",
      "settings.files.dateFormat",
    ],
  },
  {
    title: "settings.files.sectionSelection",
    rows: ["settings.files.checkboxes", "settings.files.singleClick"],
  },
]);

/** What a file is previewed as, each with its own switch. */
export const previewTypes = [
  "settings.preview.images",
  "settings.preview.documents",
  "settings.preview.media",
  "settings.preview.code",
  "settings.preview.archives",
  "settings.preview.fonts",
] as const;

export const previewEntries = pageEntries([
  {
    rows: ["settings.preview.showPanel", "settings.preview.space", "settings.preview.openImages"],
  },
  { title: "settings.preview.sectionTypes", rows: previewTypes },
  {
    title: "settings.preview.sectionPlayback",
    rows: ["settings.preview.autoplay", "settings.preview.networkLimit", "settings.preview.cache"],
  },
]);
