// What the command bar shows, and what happens when something in it is chosen.
import type { RecentItem, SearchResults, TextMatch } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { commands, findCommand, runCommand, shortcutsOf } from "../../core/commands";
import { useEnvironment } from "../../core/environment";
import { features } from "../../core/feature";
import { focusPage, keepFocus } from "../../core/focus";
import { folderName, navigate } from "../../core/navigation";
import { showError } from "../../core/notice";
import { startParams } from "../../core/params";
import { markDrawn } from "../../core/perf";
import { noFilters, type Query, SearchSession } from "../search/session";
import {
  type Candidate,
  type CommandItem,
  type FileItem,
  foundIn,
  type Group,
  groupResults,
  type Item,
} from "./items";
import { forgetPictures } from "./pictures";
import { parentFolder } from "./place-text";

interface CommandBar {
  open: boolean;
  /** Grows each time that it is asked for, also while it is open. */
  calls: number;
  /** What is in the field. */
  text: string;
  /** What `groups` belong to: the text that was searched for, empty for the start. */
  shown: string;
  groups: readonly Group[];
  /** Everything that was found, also what the list has no room for. */
  total: number;
  /** Results are still on their way. */
  more: boolean;
  /** Not everything could be searched. */
  failed: boolean;
  /** `key` of the current item. */
  current: string | null;
  /** The current item was chosen with the arrow keys and stays when the results change. */
  chosen: boolean;
}

export const useCommandBar = create<CommandBar>(() => ({
  open: false,
  calls: 0,
  text: "",
  shown: "",
  groups: [],
  total: 0,
  more: false,
  failed: false,
  current: null,
  chosen: false,
}));

const { getState, setState } = useCommandBar;

/** The first screens. Whoever wants to see more opens the results in a tab. */
const LIMIT = 40;
const HISTORY = 5;
const RECENT = 3;

const names = new SearchSession(1);

export const itemsOf = (groups: readonly Group[]): Item[] => groups.flatMap(({ items }) => items);

const currentItem = (): Item | undefined =>
  itemsOf(getState().groups).find(({ key }) => key === getState().current);

/** Read beforehand, so that the bar never waits for them. */
let history: readonly string[] = [];
let recent: readonly RecentItem[] = [];

async function loadStart(part: { searches: boolean; recent: boolean }): Promise<void> {
  // Without them, the bar still shows what else can be done.
  const [texts, items] = await Promise.all([
    part.searches ? call("library.searchHistory", { limit: HISTORY }).catch(() => null) : null,
    part.recent ? call("library.recent", { limit: RECENT }).catch(() => null) : null,
  ]);
  if (texts) history = texts.texts;
  if (items) recent = items.items;
  if (getState().open && asked === "") showStart();
}

export function setup(): void {
  on("library.changed", ({ searches, recent }) => {
    if (searches || recent) void loadStart({ searches, recent });
  });
  // The window is more urgent.
  requestIdleCallback(() => void loadStart({ searches: true, recent: true }), { timeout: 2000 });
  // The dialog has to be in the page first.
  const { bar } = startParams;
  if (bar !== null) requestAnimationFrame(() => openCommandBar({ text: bar }));
}

const recentItem = ({ path, folder }: RecentItem): FileItem => ({
  kind: "file",
  key: `file:${path}`,
  path,
  name: folderName(path),
  type: folder ? "folder" : "other",
  size: null,
  modifiedMs: null,
  method: null,
  highlights: [],
});

/** Commands that lead somewhere, shown before anything is typed. */
const GO_TO = ["settings.open", "settings.shortcuts"];

function startGroups(): Group[] {
  const goTo = readCandidates().filter(
    (candidate): candidate is Candidate & { kind: "command" } =>
      candidate.kind === "command" && GO_TO.includes(candidate.id),
  );
  const groups: Group[] = [
    {
      id: "history",
      items: history.map((text) => ({ kind: "history", key: `history:${text}`, text })),
    },
    { id: "recent", items: recent.map(recentItem) },
    { id: "goTo", items: goTo.map((item) => ({ ...item, highlights: [] })) },
  ];
  return groups.filter(({ items }) => items.length > 0);
}

const titleOf = (id: string, part: string) => id.replace(".", `.${part}.`);

/** What can be found by name besides files. */
function readCandidates(): Candidate[] {
  const { t } = useEnvironment.getState().translator;
  const found: Candidate[] = commands()
    .filter((command) => command.id !== "search.open" && command.enabled?.() !== false)
    .map((command) => {
      const title = t(titleOf(command.id, "command"));
      return {
        kind: "command",
        key: `command:${command.id}`,
        id: command.id,
        icon: command.icon,
        title,
        text: title,
        source: sourceOf(command.id),
        shortcut: shortcutsOf(command)[0],
      };
    });
  for (const { settingsSections = [] } of features()) {
    for (const { id, icon, entries = [] } of settingsSections) {
      const page = t(titleOf(id, "settings"));
      const common = { kind: "setting", section: id, icon } as const;
      found.push({ ...common, key: `setting:${id}`, title: page, text: page, page: null });
      for (const entry of entries) {
        const title = t(entry.label);
        const item = { ...common, key: `setting:${id}#${entry.id}`, title, page };
        found.push({ ...item, text: title });
        if (entry.description) found.push({ ...item, text: t(entry.description), hidden: true });
      }
    }
  }
  return found;
}

/** Parts of the interface whose commands move around. The others act on Windows or files. */
const NAVIGATION: ReadonlySet<string> = new Set(["frame", "folder", "home"]);

const sourceOf = (id: string): string =>
  NAVIGATION.has(id.split(".")[0] ?? "")
    ? "command-bar.sourceNavigation"
    : "command-bar.sourceSystem";

export function openCommandBar({ text = "" }: { text?: string } = {}): void {
  if (getState().open) {
    if (text) setText(text);
    setState(({ calls }) => ({ calls: calls + 1 }));
    return;
  }
  markDrawn("command-bar:open");
  // The files may have changed since the last time.
  forgetPictures();
  setState(({ calls }) => ({ open: true, calls: calls + 1, text, chosen: false }));
  if (text) {
    setState({ shown: "", groups: [], total: 0, more: false, failed: false, current: null });
    void search(text);
  } else showStart();
}

export function closeCommandBar(): void {
  if (!getState().open) return;
  forget();
  setState({ open: false });
  // The dialog gives the keyboard back, unless what had it is gone.
  keepFocus();
}

/** Whatever is still on its way is not shown any more. */
function forget(): void {
  request++;
  asked = "";
  waiting = null;
  names.cancel();
}

function showStart(): void {
  setState({ shown: "", total: 0, more: false, failed: false, ...withCurrent(startGroups()) });
}

/** The first item is the current one, unless another one was chosen and is still there. */
function withCurrent(groups: readonly Group[]): Partial<CommandBar> {
  const { chosen, current } = getState();
  const items = itemsOf(groups);
  if (chosen && items.some(({ key }) => key === current)) return { groups };
  return { groups, current: items[0]?.key ?? null, chosen: false };
}

/** `composing`: an input method is still at work, and the text is not what is meant yet. */
export function setText(text: string, composing = false): void {
  if (text !== getState().text) setState({ text, chosen: false });
  if (composing || text === asked) return;
  if (text.trim() === "") {
    forget();
    showStart();
  } else void search(text);
}

export const searchAgain = (): void => void search(getState().text);

const queryFor = (text: string): Query => ({
  text,
  scope: "names",
  filters: noFilters,
  sort: "relevance",
  descending: false,
  collation: "pinyin",
  offset: 0,
  limit: LIMIT,
});

/** Grows with every search, so that late answers are recognised. */
let request = 0;
/** The text of the last search. */
let asked = "";
/** How the first result is opened as soon as it is known: Enter came before the results. */
let waiting: How | null = null;

/** Files and commands appear together: the order of the kinds depends on both. */
async function search(text: string): Promise<void> {
  const mine = ++request;
  const since = performance.now();
  asked = text;
  waiting = null;
  // Each time anew: what can be done changes while a folder is being read behind the bar.
  const candidates = readCandidates();
  let files: SearchResults | null = null;
  let matches: readonly TextMatch[] | null = null;
  let failed = false;
  const show = () => {
    if (mine !== request) return;
    const found = foundIn(candidates, matches ?? []);
    setState({
      shown: text,
      total: (files?.total ?? 0) + found.length,
      more: files?.more ?? false,
      failed: failed || (files?.error ?? null) !== null,
      ...withCurrent(groupResults(files?.hits ?? [], found)),
    });
  };
  const [answer, texts] = await Promise.allSettled([
    names.run(queryFor(text), (later) => {
      files = later;
      if (matches) show();
    }),
    call("search.matchTexts", { text, candidates: candidates.map((item) => item.text) }),
  ]);
  if (mine !== request) return;
  if (answer.status === "fulfilled") files ??= answer.value;
  matches = texts.status === "fulfilled" ? texts.value.matches : [];
  failed = answer.status === "rejected" || texts.status === "rejected";
  show();
  markDrawn("command-bar:results", since);
  const how: How | null = waiting;
  waiting = null;
  if (how) runCurrent(how);
}

/** Moves the current item, around the ends. */
export function step(by: 1 | -1): void {
  const items = itemsOf(getState().groups);
  const at = items.findIndex(({ key }) => key === getState().current);
  const next = items.at((at + by) % items.length);
  if (next) setState({ current: next.key, chosen: true });
}

export type How =
  /** Opens the file, runs the command. */
  | "open"
  /** Opens the folder that the file is in. */
  | "location";

/** With text that was not searched yet, waits for its results: they are what is meant. */
export function runCurrent(how: How = "open"): void {
  const { text, shown, chosen } = getState();
  if (!chosen && text.trim() !== "" && text !== shown) {
    waiting = how;
    return;
  }
  const item = currentItem();
  if (item) run(item, how);
}

/** The page has the keyboard again before anything happens there. */
function leave(): void {
  const { shown } = getState();
  if (shown) call("library.recordSearch", { text: shown.trim() }).catch(() => undefined);
  closeCommandBar();
  focusPage();
}

export function run(item: Item, how: How = "open"): void {
  if (item.kind === "history") {
    if (how === "open") setText(item.text);
  } else if (item.kind === "file") {
    leave();
    if (how === "location") openLocation(item.path);
    else openFile(item);
  } else if (how === "location") {
    // A command is nowhere.
  } else if (item.kind === "setting") {
    leave();
    navigate.to({ kind: "settings", section: item.section });
  } else {
    leave();
    runCommand(item.id);
  }
}

function openLocation(path: string): void {
  const folder = parentFolder(path);
  if (folder) navigate.to({ kind: "folder", path: folder });
}

function openFile({ path, type }: FileItem): void {
  if (type === "folder") navigate.to({ kind: "folder", path });
  else {
    call("shell.open", { items: [{ kind: "path", path }], app: null, elevated: false })
      .then(() => call("library.recordOpened", { paths: [path] }).catch(() => undefined))
      .catch(showError);
  }
}

/** The command in the list that has this shortcut. */
export const itemWithShortcut = (pressed: string): CommandItem | undefined =>
  itemsOf(getState().groups).find((item): item is CommandItem => {
    const command = item.kind === "command" ? findCommand(item.id) : undefined;
    return command !== undefined && shortcutsOf(command).includes(pressed);
  });

export async function clearHistory(): Promise<void> {
  const before = history;
  history = [];
  showStart();
  try {
    await call("library.clearSearchHistory");
  } catch (error) {
    history = before;
    if (getState().open && asked === "") showStart();
    showError(error);
  }
}
