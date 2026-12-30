// How a part of the interface plugs in. A feature is a folder `features/<id>/` whose
// `index.ts` exports a `Feature`; nothing else has to be edited to add one.
import type { Icon } from "@phosphor-icons/react";
import type { ComponentType } from "react";
import type { Place, PlaceKind } from "./navigation";

export interface CommandSpec {
  /** `<feature>.<name>`. Its title is the message `<feature>.command.<name>`. */
  id: string;
  icon?: Icon;
  /** Default shortcuts, for example `Ctrl+Shift+F`. People can change them. */
  shortcuts?: readonly string[];
  /** False hides the command and lets its shortcut pass through. */
  enabled?: () => boolean;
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

export interface Feature {
  id: string;
  commands?: readonly CommandSpec[];
  pages?: { [K in PlaceKind]?: ComponentType<{ place: Extract<Place, { kind: K }> }> };
  slots?: { [S in Slot]?: ComponentType };
  folderViews?: readonly FolderView[];
  /** Default values of the feature's settings. Keys are `<feature>.<name>`. */
  settings?: Readonly<Record<string, unknown>>;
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
