// What the home page shows. It stays when the page is left, so that it is there at once when
// someone comes back, and follows what happens meanwhile.
import type { RecentItem } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { isInside, pathKey } from "./paths";

interface HomeState {
  /** Files that were opened last, the newest first. `null` until they are read. */
  recent: readonly RecentItem[] | null;
  recentFailed: boolean;
  /** Folders for the page, in an order that stays while it is open. `null` until it is known. */
  folders: readonly string[] | null;
  foldersFailed: boolean;
  /** Folders that are not to be shown here, as they were written down. */
  hidden: readonly string[];
}

export const useHome = create<HomeState>(() => ({
  recent: null,
  recentFailed: false,
  folders: null,
  foldersFailed: false,
  hidden: [],
}));
const { getState, setState } = useHome;

/** More than a row has room for, so that others move up when some are hidden. */
const FREQUENT = 30;
export const MOST_RECENT = 4;
export const MOST_FOLDERS = 6;

/** Undefined where no page of the settings offers it yet, and then it is on. */
export const keepsRecent = (settings: Readonly<Record<string, unknown>>): boolean =>
  settings["settings.keepRecent"] !== false;
export const useKeepsRecent = (): boolean => useSettings(keepsRecent);

/** Favourites first, then what is used often. None twice, and none that is excluded. */
export function foldersOf(
  favorites: readonly string[],
  frequent: readonly string[],
  excluded: readonly string[],
): string[] {
  const seen = new Set<string>();
  return [...favorites, ...frequent].filter((path) => {
    const key = pathKey(path);
    if (seen.has(key) || isInside(path, excluded)) return false;
    seen.add(key);
    return true;
  });
}

/** What is still there keeps its place, and what is new comes after it. */
export function keepOrder(before: readonly string[], now: readonly string[]): string[] {
  const current = new Map(now.map((path) => [pathKey(path), path]));
  const kept = before.filter((path) => current.has(pathKey(path)));
  const known = new Set(kept.map(pathKey));
  return [...kept, ...now.filter((path) => !known.has(pathKey(path)))];
}

let favorites: readonly string[] | null = null;
let frequent: readonly string[] | null = null;
let excluded: readonly string[] = [];
/** The page is on screen, so its folders stay where they are. */
let onScreen = false;

function showFolders(failed: boolean): void {
  if (favorites === null && frequent === null) {
    setState({ foldersFailed: failed });
    return;
  }
  const next = foldersOf(favorites ?? [], frequent ?? [], excluded);
  const before = getState().folders;
  setState({ folders: before && onScreen ? keepOrder(before, next) : next, foldersFailed: false });
}

let recentRequest = 0;
async function loadRecent(): Promise<void> {
  const own = ++recentRequest;
  try {
    const { items } = await call("library.recent", { limit: MOST_RECENT, folders: false });
    if (own === recentRequest) setState({ recent: items, recentFailed: false });
  } catch {
    // What was read before is still true enough.
    if (own === recentRequest) setState(({ recent }) => ({ recentFailed: recent === null }));
  }
}

let folderRequest = 0;
async function loadFolders(): Promise<void> {
  const own = ++folderRequest;
  // Together, so that none appears and goes again or changes its place.
  const [marked, used, hidden, index] = await Promise.allSettled([
    call("library.favorites"),
    call("library.frequent", { limit: FREQUENT }),
    call("library.hiddenFolders"),
    call("search.indexStatus"),
  ]);
  if (own !== folderRequest) return;
  if (index.status === "fulfilled") excluded = index.value.excluded;
  if (hidden.status === "fulfilled") setState({ hidden: hidden.value.paths });
  if (marked.status === "fulfilled") {
    // Whether it is a folder is not known while its place cannot be reached.
    favorites = marked.value.items.flatMap(({ path, folder }) => (folder ? [path] : []));
  }
  if (used.status === "fulfilled") frequent = used.value.items.map(({ path }) => path);
  showFolders(marked.status === "rejected" && used.status === "rejected");
}

let started = false;

/** Reads everything, each part by itself. Later it only follows the changes. */
function startHome(): void {
  if (started) return;
  started = true;
  void loadRecent();
  void loadFolders();
  on("library.changed", (changed) => {
    if (changed.recent) void loadRecent();
    if (changed.recent || changed.favorites) void loadFolders();
  });
  on("search.indexStatusChanged", (status) => {
    if (status.excluded.join("\n") === excluded.join("\n")) return;
    void loadRecent();
    void loadFolders();
  });
  useSettings.subscribe((now, before) => {
    if (keepsRecent(now) === keepsRecent(before)) return;
    void loadRecent();
    void loadFolders();
  });
}

/** Returns what to do when the page goes. */
export function enterHome(): () => void {
  startHome();
  if (getState().recentFailed) void loadRecent();
  if (getState().folders) showFolders(false);
  else if (getState().foldersFailed) void loadFolders();
  onScreen = true;
  return () => {
    onScreen = false;
  };
}

export function retryRecent(): void {
  setState({ recentFailed: false });
  void loadRecent();
}

export function retryFolders(): void {
  setState({ foldersFailed: false });
  void loadFolders();
}

const isHidden = (path: string, hidden: readonly string[]) =>
  hidden.some((each) => pathKey(each) === pathKey(path));

/** The folders that are drawn, at most as many as there is room for. */
export const shownFolders = (
  { folders, hidden }: Pick<HomeState, "folders" | "hidden">,
  most: number,
): readonly string[] => (folders ?? []).filter((path) => !isHidden(path, hidden)).slice(0, most);

/** Shown at once. What was hidden stays a favourite. */
export async function setFolderShown(path: string, shown: boolean): Promise<void> {
  const before = getState().hidden;
  const others = before.filter((each) => pathKey(each) !== pathKey(path));
  const hidden = shown ? others : [...others, path];
  setState({ hidden });
  try {
    await call("library.setHiddenFolders", { paths: hidden });
  } catch (error) {
    if (getState().hidden === hidden) setState({ hidden: before });
    showError(error);
  }
}
