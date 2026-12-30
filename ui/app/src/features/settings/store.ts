import type { ComponentType } from "react";
import { create } from "zustand";
import { features, type SettingsSection } from "../../core/feature";

interface State {
  open: boolean;
  /** Stays when the window closes, so that it opens again at the same page. */
  section: string | null;
  /** The setting that was asked for. A new object each time, also for the same one. */
  target: { id: string } | null;
  /** What has been read so far. The start of the application goes without all of it. */
  Window: ComponentType | null;
  pages: Readonly<Record<string, ComponentType>>;
}

export const useSettingsWindow = create<State>(() => ({
  open: false,
  section: null,
  target: null,
  Window: null,
  pages: {},
}));
const { getState, setState } = useSettingsWindow;

export const sections = (): readonly SettingsSection[] =>
  features()
    .flatMap((feature) => feature.settingsSections ?? [])
    .toSorted((a, b) => a.order - b.order);

/** `settings.appearance` is named by the message `settings.settings.appearance`. */
export const sectionTitle = (id: string): string => id.replace(".", ".settings.");

async function loadPage({ id, load }: SettingsSection): Promise<void> {
  if (getState().pages[id]) return;
  const { default: page } = await load();
  setState(({ pages }) => ({ pages: { ...pages, [id]: page } }));
}

async function loadWindow(): Promise<void> {
  if (!getState().Window) setState({ Window: (await import("./window")).SettingsWindow });
}

/**
 * Opens the settings at a page, or where they were last, and shows one setting of it. `section`
 * and `entry` are the ids that a feature registered, for example `settings.appearance`.
 */
export async function openSettings(section?: string, entry?: string): Promise<void> {
  const all = sections();
  const wanted = section ?? getState().section;
  const page = all.find(({ id }) => id === wanted) ?? all[0];
  if (!page) return;
  await Promise.all([loadWindow(), loadPage(page)]);
  setState({ open: true, section: page.id, target: entry ? { id: entry } : null });
  // The others are there when they are chosen.
  await Promise.all(all.map(loadPage));
}

export const closeSettings = (): void => setState({ open: false, target: null });

/** Goes to another page of the open window. */
export const showSection = (section: string): void => setState({ section, target: null });
