// What the home page shows. It stays when the page is left, so that it is there at once when
// someone comes back. What changes meanwhile is read then.
import type { RecentItem } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { loadLocations } from "../../core/locations";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { refreshAnswers } from "./answers";
import { PATIENCE_MS } from "./hooks";
import { keepsRecent, onKeepsRecent } from "./keeps";
import { isAmong, isInside, pathKey } from "./paths";

interface HomeState {
  /** Whether files and folders are written down. Changes together with what is read. */
  keeps: boolean;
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
  keeps: true,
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

let keeps = true;
let favorites: readonly string[] | null = null;
let frequent: readonly string[] | null = null;
let excluded: readonly string[] = [];

/** When the page was opened, or `null` while it is not on screen. */
let opened: number | null = null;
/** The folders have found their places since then. */
let placed = false;
/** Someone has seen the page, and what has failed with it. */
let visited = false;

function showFolders(failed: boolean): void {
  if (favorites === null && frequent === null) {
    setState({ foldersFailed: failed });
    return;
  }
  const next = foldersOf(favorites ?? [], frequent ?? [], excluded);
  const before = getState().folders;
  // An answer that comes late does not move what someone may be pointing at.
  const stays = opened !== null && (placed || performance.now() - opened > PATIENCE_MS);
  setState({ folders: before && stays ? keepOrder(before, next) : next, foldersFailed: false });
}

let recentRequest = 0;
async function loadRecent(): Promise<void> {
  const own = ++recentRequest;
  try {
    const { items } = await call("library.recent", { limit: MOST_RECENT, folders: false });
    if (own === recentRequest) setState({ keeps, recent: items, recentFailed: false });
  } catch {
    if (own !== recentRequest) return;
    // What was read before is still true enough, unless it was with the other setting.
    const recent = getState().keeps === keeps ? getState().recent : null;
    setState({ keeps, recent, recentFailed: recent === null });
  }
}

/** Hidden folders as the host has them. `null` until they are read. */
let stored: readonly string[] | null = null;
interface Change {
  path: string;
  shown: boolean;
}
/** Changes that are still on their way to the host, the oldest first. */
let changes: readonly Change[] = [];
/** How many the host has stored. */
let saved = 0;
let saving = Promise.resolve();

function withChange(paths: readonly string[], { path, shown }: Change): readonly string[] {
  const others = paths.filter((each) => pathKey(each) !== pathKey(path));
  return shown ? others : [...others, path];
}
const showHidden = () => setState({ hidden: changes.reduce(withChange, stored ?? []) });

let folderRequest = 0;
async function loadFolders(): Promise<void> {
  const own = ++folderRequest;
  const before = saved;
  // Together, so that none appears and goes again or changes its place.
  const [marked, used, hidden, index] = await Promise.allSettled([
    call("library.favorites"),
    call("library.frequent", { limit: FREQUENT }),
    call("library.hiddenFolders"),
    call("search.indexStatus"),
  ]);
  if (own !== folderRequest) return;
  if (index.status === "fulfilled") excluded = index.value.excluded;
  // Something newer was stored while this answer was on its way.
  if (hidden.status === "fulfilled" && saved === before) stored = hidden.value.paths;
  showHidden();
  if (marked.status === "fulfilled") {
    // Whether it is a folder is not known while its place cannot be reached.
    favorites = marked.value.items.flatMap(({ path, folder }) => (folder ? [path] : []));
  }
  if (used.status === "fulfilled") frequent = used.value.items.map(({ path }) => path);
  showFolders(marked.status === "rejected" && used.status === "rejected");
  placed = opened !== null;
}

/** What has to be read again when the page is opened. */
const missed = new Set<() => Promise<void>>();
function follow(...loads: (() => Promise<void>)[]): void {
  for (const load of loads) {
    if (opened === null) missed.add(load);
    else void load();
  }
}

let started = false;

/** Reads everything, each part by itself. Later it only follows the changes. */
export function startHome(): void {
  if (started) return;
  started = true;
  keeps = keepsRecent(useSettings.getState());
  setState({ keeps });
  void loadRecent();
  void loadFolders();
  on("library.changed", (changed) => {
    if (changed.recent) follow(loadRecent);
    if (changed.recent || changed.favorites) follow(loadFolders);
  });
  on("search.indexStatusChanged", (status) => {
    if (status.excluded.join("\n") !== excluded.join("\n")) follow(loadRecent, loadFolders);
  });
  onKeepsRecent((now) => {
    keeps = now;
    // What is not kept any more is not even seen for a moment.
    if (opened === null) setState({ keeps, recent: null, folders: null });
    follow(loadRecent, loadFolders);
  });
}

/** Returns what to do when the page goes. */
export function enterHome(): () => void {
  startHome();
  const { recentFailed, folders, foldersFailed } = getState();
  if (visited) {
    if (recentFailed) missed.add(loadRecent);
    if (foldersFailed || (folders && stored === null)) missed.add(loadFolders);
  }
  visited = true;
  if (folders) showFolders(false);
  opened = performance.now();
  placed = folders !== null && !missed.has(loadFolders);
  for (const load of missed) void load();
  missed.clear();
  return () => {
    opened = null;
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

/** Reads all of it once more, also what is known about single files and folders. */
export function refreshHome(): void {
  refreshAnswers();
  void loadRecent();
  void loadFolders();
  void loadLocations();
}

/** The folders that are drawn, at most as many as there is room for. */
export const shownFolders = (
  { folders, hidden }: Pick<HomeState, "folders" | "hidden">,
  most: number,
): readonly string[] => (folders ?? []).filter((path) => !isAmong(path, hidden)).slice(0, most);

async function save(change: Change): Promise<void> {
  try {
    // The host takes the whole list, so none that was hidden before may be missing.
    stored ??= (await call("library.hiddenFolders")).paths;
    const paths = [...withChange(stored, change)];
    await call("library.setHiddenFolders", { paths });
    stored = paths;
    saved += 1;
  } catch (error) {
    showError(error);
  }
  changes = changes.filter((each) => each !== change);
  showHidden();
}

/** Shown at once, and stored one after the other. What is hidden stays a favourite. */
export function setFolderShown(path: string, shown: boolean): void {
  const change = { path, shown };
  changes = [...changes, change];
  showHidden();
  saving = saving.then(() => save(change));
}
