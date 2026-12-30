import type { ComponentType } from "react";
import { create } from "zustand";
import { features, type SettingsSection } from "../../core/feature";
import { showError } from "../../core/notice";

/** A page below one of the settings, such as the activity below the page about privacy. */
export interface Subpage {
  /** Message with its title. */
  title: string;
  load: () => Promise<{ default: ComponentType }>;
}

interface State {
  open: boolean;
  /** Stays when the window closes, so that it opens again at the same page. */
  section: string | null;
  /** The setting that was asked for. A new object each time, also for the same one. */
  target: { id: string } | null;
  /** Shown in place of the page. `from` gets the keyboard back. */
  subpage: { title: string; Page: ComponentType; from: HTMLElement } | null;
  /** What is typed into the search. */
  query: string;
  /** What has been read so far. The start of the application goes without all of it. */
  Window: ComponentType | null;
  pages: Readonly<Record<string, ComponentType>>;
}

export const useSettingsWindow = create<State>(() => ({
  open: false,
  section: null,
  target: null,
  subpage: null,
  query: "",
  Window: null,
  pages: {},
}));
const { getState, setState } = useSettingsWindow;

const registered = () => features().flatMap((feature) => feature.settingsSections ?? []);

/** A page is left out while the features are missing that use its settings. */
const isThere = ({ entries }: SettingsSection): boolean =>
  !entries?.length || entries.some(({ shown }) => shown?.() !== false);

export const sections = (): readonly SettingsSection[] =>
  registered()
    .filter(isThere)
    .toSorted((a, b) => a.order - b.order);

/** `id` of the part of the window with the page. As a target it means the whole page. */
export const PANEL = "settings-panel";

/** `settings.appearance` is named by the message `settings.settings.appearance`. */
export const sectionTitle = (id: string): string => id.replace(".", ".settings.");

async function loadPage({ id, load }: SettingsSection): Promise<void> {
  if (getState().pages[id]) return;
  const { default: page } = await load();
  setState(({ pages }) => ({ pages: { ...pages, [id]: page } }));
}

/** Counts what was asked for, because a page can take a moment to be read. */
let asked = 0;

async function loadWindow(): Promise<void> {
  if (!getState().Window) setState({ Window: (await import("./window")).SettingsWindow });
}

/** Reads the window ahead, so that nothing is missing in between when it opens. */
export const prepareSettings = (): void => void loadWindow().catch(() => undefined);

/**
 * Opens the settings at a page, or where they were last, and shows one setting of it. `section`
 * and `entry` are the ids that a feature registered, for example `settings.appearance`.
 */
export async function openSettings(section?: string, entry?: string): Promise<void> {
  const all = sections();
  const wanted = section ?? getState().section;
  const page = all.find(({ id }) => id === wanted) ?? all[0];
  if (!page) return;
  asked += 1;
  const own = asked;
  const [windowRead, pageRead] = await Promise.allSettled([loadWindow(), loadPage(page)]);
  if (windowRead.status === "rejected") throw windowRead.reason;
  if (own !== asked) return;
  const target = entry ? { id: entry } : null;
  setState(({ open, query }) => ({
    open: true,
    section: page.id,
    target,
    subpage: null,
    query: open ? query : "",
  }));
  // One page that cannot be read does not keep the others away.
  if (pageRead.status === "rejected") showError(pageRead.reason);
  // They are there when they are chosen. Until then a failure is no news.
  await Promise.allSettled(all.map(loadPage));
}

export function closeSettings(): void {
  asked += 1;
  setState({ open: false, target: null });
}

export const setQuery = (query: string): void => setState({ query });

/** Goes to another page of the open window. */
export function showSection(section: string): void {
  asked += 1;
  setState({ section, target: null, subpage: null });
  const page = sections().find(({ id }) => id === section);
  if (page) loadPage(page).catch(showError);
}

/** `from` is what opens it. */
export async function openSubpage({ title, load }: Subpage, from: HTMLElement): Promise<void> {
  asked += 1;
  const own = asked;
  const { default: Page } = await load();
  // Another page may have been chosen in the meantime, or the window closed.
  if (own === asked) setState({ subpage: { title, Page, from }, target: null });
}

export const closeSubpage = (): void => setState({ subpage: null });

/**
 * The page about connected applications, if a feature has one. It belongs to a feature named
 * `mcp`, or is itself named so.
 */
export const appsSection = (): SettingsSection | undefined =>
  registered().find((section) => section.id.split(".").includes("mcp") && isThere(section));

/** Goes to the connected applications. The page can name them as the entry `<section>.apps`. */
export async function openApps(): Promise<void> {
  const section = appsSection();
  const apps = section?.entries?.find(({ id }) => id === `${section.id}.apps`);
  if (section) await openSettings(section.id, apps?.id ?? PANEL);
}
