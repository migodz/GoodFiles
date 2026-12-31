// How a part of the interface plugs in. A feature is a folder `features/<id>/` whose
// `index.ts` exports a `Feature`; nothing else has to be edited to add one.
// The start reads every `index.ts` with all that it imports. Components that are not on screen
// then belong in `later`, and what commands do in `laterRun`, see later.tsx.
import type { Icon } from "@phosphor-icons/react";
import type { ComponentType } from "react";
import { partOf } from "./later";
import type { Place, PlaceKind } from "./navigation";

/** Anything that tells when it changed, such as a zustand store. */
export interface Watched {
  subscribe(changed: () => void): () => void;
}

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
  /** Only what is on screen at the start, such as in a toolbar. For others see `Feature.icons`. */
  icon?: Icon;
  /** Default shortcuts, for example `Ctrl+Shift+F`. People can change them. */
  shortcuts?: readonly string[];
  /** Runs again and again while the shortcut is held down, as for moving. */
  repeats?: boolean;
  /**
   * Where the shortcut works. `files`: only in the page. `noText`: everywhere but in a text field,
   * as for whatever changes files, because nobody expects that while typing. `files` includes it.
   */
  within?: "files" | "noText";
  /**
   * True lets the shortcut work now although a dialog is open. By default a dialog keeps all
   * keys from the page behind it.
   */
  overDialog?: () => boolean;
  run: () => void | Promise<void>;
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
  order: number;
  component: ComponentType;
  /** What the settings search finds on this page. */
  entries?: readonly SettingsEntry[];
}

export interface SettingsEntry {
  /** `id` of the element to scroll to. */
  id: string;
  /** Message with the name of the setting. */
  label: string;
  /** Message with its explanation, searched as well. */
  description?: string;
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
  /**
   * Icons of commands that only menus and the command bar show, by command. They are read after
   * the start: `icons: () => import("./icons").then((m) => m.icons)`.
   */
  icons?: () => Promise<Readonly<Record<string, Icon>>>;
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
  for (const { id, commands = [], icons } of installed) {
    if (!icons) continue;
    partOf(async () => {
      for (const [name, icon] of Object.entries(await icons())) {
        const command = commands.find((each) => each.id === name);
        if (!command) throw new Error(`${id} has an icon for ${name}, but no such command`);
        command.icon = icon;
      }
    });
  }
}

export const features = (): readonly Feature[] => installed;

/** The page for a kind of place, when a feature provides one. */
export const pageOf = (kind: PlaceKind) =>
  features()
    .map((feature) => feature.pages?.[kind])
    .find(Boolean) as ComponentType<{ place: Place }> | undefined;
