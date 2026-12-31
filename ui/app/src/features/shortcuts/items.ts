// Which shortcuts there are, in which order and under which name. Everything comes from what
// the features have registered; this file only knows the order of docs/design/keyboard.md.
import type { Translator } from "@goodfiles/i18n";
import { commandTitle } from "../../core/command-items";
import { commands } from "../../core/commands";
import { type CommandGroup, type CommandSpec, type FixedKeys, features } from "../../core/feature";

export type Texts = Pick<Translator, "t" | "has">;

export type Item = { id: string; title: string } & (
  | { kind: "command"; command: CommandSpec }
  | { kind: "keys"; keys: FixedKeys }
  /** The one that works in every application. The host keeps it. */
  | { kind: "global" }
);

export interface Section {
  group: CommandGroup;
  /** Message with the title. */
  title: string;
  items: readonly Item[];
}

export const GLOBAL = "globalSearch";

/**
 * A command is found here by the part of its id after the dot. It then has its place and,
 * where there is one, the name `shortcuts.<part>`. All others follow in the order in which
 * they are registered, with their own titles.
 */
const ORDER: Readonly<Record<CommandGroup, readonly string[]>> = {
  search: [
    "searchFilesAndCommands",
    "filterFolder",
    "searchAll",
    "searchContents",
    "aiActions",
    GLOBAL,
    "openSettings",
    "showShortcuts",
  ],
  files: [
    "open",
    "preview",
    "rename",
    "moveTo",
    "copyTo",
    "newFolder",
    "copyPath",
    "properties",
    "undo",
    "redo",
    "delete",
    "openInNewTab",
    "cut",
    "copy",
    "paste",
    "newFromClipboard",
    "deletePermanently",
    "systemMenu",
    "selectAll",
    "clearSelection",
  ],
  navigation: [
    "back",
    "forward",
    "parentFolder",
    "editPath",
    "goHome",
    "nextTab",
    "previousTab",
    "nextArea",
    "previousArea",
    "refresh",
  ],
  windows: [
    "newTab",
    "closeTab",
    "reopenTab",
    "openSplitView",
    "toggleSidebar",
    "togglePreview",
    "newWindow",
  ],
  view: [
    "viewList",
    "viewGallery",
    "viewColumns",
    "viewTimeline",
    "zoomIn",
    "zoomOut",
    "fullScreen",
    "resetZoom",
    "toggleHidden",
    "sortByName",
    "sortByModified",
    "sortBySize",
  ],
  split: ["copyRight", "copyLeft", "moveRight", "moveLeft"],
  quickPreview: [],
  palette: [],
  viewer: ["previousImage", "nextImage", "zoomIn", "zoomOut", "rotateImage"],
  editor: ["undo", "redo"],
};
const GROUPS = Object.keys(ORDER) as readonly CommandGroup[];

/** Where the id says something else than the design. */
const NAMES: Readonly<Record<string, string>> = {
  "folder.up": "parentFolder",
  "search.open": "searchFilesAndCommands",
  "settings.open": "openSettings",
  "shortcuts.open": "showShortcuts",
};

/** Features that work in a place of their own. */
const APART: Readonly<Record<string, CommandGroup>> = {
  "command-bar": "palette",
  viewer: "viewer",
  "image-edit": "editor",
};

/** For commands without a group whose name is not known. */
const USUAL: Readonly<Record<string, CommandGroup>> = {
  folder: "files",
  operations: "files",
  properties: "files",
  "recycle-bin": "files",
  tags: "files",
  transfers: "files",
  home: "navigation",
  recent: "navigation",
  frame: "windows",
  gallery: "view",
  preview: "view",
};

const nameOf = (id: string): string => NAMES[id] ?? id.slice(id.indexOf(".") + 1);

export function groupOf({ id, group }: Pick<CommandSpec, "id" | "group">): CommandGroup {
  const feature = id.split(".")[0] ?? "";
  return (
    group ??
    APART[feature] ??
    GROUPS.find((each) => ORDER[each].includes(nameOf(id))) ??
    USUAL[feature] ??
    "search"
  );
}

function titleOf(id: string, group: CommandGroup, own: string, { t, has }: Texts): string {
  const name = nameOf(id);
  const known = `shortcuts.${name}`;
  return ORDER[group].includes(name) && has(known) ? t(known) : own;
}

export const commandName = (command: CommandSpec, text: Texts): string =>
  titleOf(command.id, groupOf(command), commandTitle(command.id, text.t), text);

export const fixedTitle = ({ id, group }: FixedKeys, text: Texts): string =>
  titleOf(id, group, text.t(id.replace(".", ".keys.")), text);

export function readSections(text: Texts): readonly Section[] {
  const all: (Item & { group: CommandGroup })[] = commands().map((command) => ({
    kind: "command",
    id: command.id,
    title: commandName(command, text),
    group: groupOf(command),
    command,
  }));
  for (const keys of features().flatMap((feature) => feature.keys ?? [])) {
    all.push({ kind: "keys", id: keys.id, title: fixedTitle(keys, text), group: keys.group, keys });
  }
  all.push({ kind: "global", id: GLOBAL, title: text.t(`shortcuts.${GLOBAL}`), group: "search" });
  return GROUPS.map((group) => {
    const place = ({ id }: Item) => {
      const at = ORDER[group].indexOf(nameOf(id));
      return at < 0 ? ORDER[group].length : at;
    };
    return {
      group,
      title: `shortcuts.section${group.charAt(0).toUpperCase()}${group.slice(1)}`,
      items: all.filter((item) => item.group === group).toSorted((a, b) => place(a) - place(b)),
    };
  }).filter(({ items }) => items.length > 0);
}
