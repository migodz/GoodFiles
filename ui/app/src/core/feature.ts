// How a part of the interface plugs in. A feature is a folder `features/<id>/` whose
// `index.ts` exports a `Feature`; nothing else has to be edited to add one.
import type { Icon } from "@phosphor-icons/react";
import type { ComponentType } from "react";
import type { Place, PlaceKind } from "./navigation";

/** Anything that tells when it changed, such as a zustand store. */
export interface Watched {
  subscribe(changed: () => void): () => void;
}

/**
 * What a command belongs to in the lists of shortcuts, and where it works. The first six are the
 * window and the files in it, where a shortcut can have only one meaning. Each of the others is
 * a place of its own.
 */
export type CommandGroup =
  | "search"
  | "files"
  | "navigation"
  | "windows"
  | "view"
  | "split"
  | "quickPreview"
  | "palette"
  | "viewer"
  | "editor";

export type CommandSpec = CommandBase & (Always | Sometimes);

interface Always {
  enabled?: undefined;
  watch?: undefined;
}

interface Sometimes {
  /** False hides the command and lets its shortcut pass through. */
  enabled: () => boolean;
  /** Stores that `enabled` reads, so that buttons and menus follow. */
  watch: readonly Watched[];
}

interface CommandBase {
  /** `<feature>.<name>`. Its title is the message `<feature>.command.<name>`. */
  id: string;
  icon?: Icon;
  /** Default shortcuts, for example `Ctrl+Shift+F`. People can change them. */
  shortcuts?: readonly string[];
  /** Without one, the feature decides; see `features/shortcuts/items.ts`. */
  group?: CommandGroup;
  /**
   * True lets the shortcut work now although a dialog is open. By default a dialog keeps all
   * keys from the page behind it.
   */
  overDialog?: () => boolean;
  run: () => void | Promise<void>;
}

/** Keys that work in one place and cannot be changed, such as the arrow keys in a list. */
export interface FixedKeys {
  /** `<feature>.<name>`. The title is the message `<feature>.keys.<name>`. */
  id: string;
  group: CommandGroup;
  /** Left out when any text can be typed. */
  shortcuts?: readonly string[];
  /** Work here as well, and are only listed where there is room for them. */
  also?: readonly string[];
}

/** Fixed positions in the window where a feature can add something. */
export type Slot =
  | "sidebar"
  | "titleBar"
  /** Right part of the toolbar above a page. */
  | "toolbar"
  /** Floating panel on the right. */
  | "preview"
  /** Floating bar at the bottom, for example actions on the selection. */
  | "actionBar"
  /** Dialogs, menus and anything else above the page. */
  | "overlay";

export interface FolderView {
  /** `<feature>.<name>`; the label is the message `<feature>.view.<name>`. */
  id: string;
  icon: Icon;
  order: number;
  component: ComponentType;
}

/** One page of the settings. Any feature can add its own. */
export interface SettingsSection {
  /** `<feature>.<name>`; the title is the message `<feature>.settings.<name>`. */
  id: string;
  icon: Icon;
  /**
   * The hundreds divide the navigation into groups: 100 for the interface, 200 for AI and MCP,
   * 300 for shortcuts, privacy and the application itself.
   */
  order: number;
  /** Reads the page when the settings open: `() => import("./general-settings")`. */
  load: () => Promise<{ default: ComponentType }>;
  /** What the settings search finds on this page. */
  entries?: readonly SettingsEntry[];
}

export interface SettingsEntry {
  /** `id` of the element to scroll to; its first control receives the keyboard. */
  id: string;
  /** Message with the name of the setting. */
  label: string;
  /** Message with its explanation, searched as well. */
  description?: string;
  /** Message with the title of the group that it stands in. */
  group?: string;
  /** Messages with what can be chosen, for example the names of the themes. */
  choices?: readonly string[];
  /** False leaves out what the page does not show now. */
  shown?: () => boolean;
}

/** A state of the interface that is photographed for review; see `states.ts` of a feature. */
export interface ScreenState {
  /** `<feature>` or `<feature>-<state>`, used as the file name. */
  name: string;
  /** Address parameters, see params.ts. */
  query: Readonly<Record<string, string>>;
  /** What must be on screen before the picture is taken: a role, a message or both. */
  shows: { role?: string; message?: string };
}

export interface Feature {
  id: string;
  commands?: readonly CommandSpec[];
  /** Listed with the shortcuts of the commands. The feature listens for them itself. */
  keys?: readonly FixedKeys[];
  pages?: { [K in PlaceKind]?: ComponentType<{ place: Extract<Place, { kind: K }> }> };
  slots?: { [S in Slot]?: ComponentType };
  folderViews?: readonly FolderView[];
  /** Default values of the feature's settings. Keys are `<feature>.<name>`. */
  settings?: Readonly<Record<string, unknown>>;
  settingsSections?: readonly SettingsSection[];
  /** Runs once, before the first drawing. */
  setup?: () => void;
}

/** Checks an entry's types without widening them. */
export const defineFeature = (feature: Feature): Feature => feature;

let installed: readonly Feature[] = [];

/** Called once by `main.tsx`, before anything else of the core is used. */
export function installFeatures(found: readonly Feature[]): void {
  installed = found.toSorted((a, b) => a.id.localeCompare(b.id));
}

export const features = (): readonly Feature[] => installed;

/** The page for a kind of place, when a feature provides one. */
export const pageOf = (kind: PlaceKind) =>
  features()
    .map((feature) => feature.pages?.[kind])
    .find(Boolean) as ComponentType<{ place: Place }> | undefined;
