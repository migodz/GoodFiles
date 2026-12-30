// What the command bar shows, and what happens when something in it is chosen.
import type { RecentItem, SearchResults, TextMatch } from "@goodfiles/contracts";
import type { Translator } from "@goodfiles/i18n";
import tokens from "@goodfiles/tokens/tokens.json";
import { FileMagnifyingGlass, GlobeHemisphereEast } from "@phosphor-icons/react";
import { flushSync } from "react-dom";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { commands, findCommand, needsKey, runCommand, shortcutsOf } from "../../core/commands";
import { useEnvironment } from "../../core/environment";
import { focusPage, keepFocus } from "../../core/focus";
import { folderName, navigate } from "../../core/navigation";
import { showError } from "../../core/notice";
import { startParams } from "../../core/params";
import { markDrawn } from "../../core/perf";
import { closeFloating } from "../frame/floating-sidebar";
import { type Conditions, filtersOf, noConditions, onlyFiles } from "../search/conditions";
import type { Focused } from "../search/conditions-row";
import {
  followIndex,
  indexNotice,
  isIndexing,
  type Notice,
  remedyOf,
  useIndex,
} from "../search/index-status";
import { NOTICE_ICONS } from "../search/notice";
import { type Query, SearchSession } from "../search/session";
import { followTags } from "../search/tags";
import { candidatesOf } from "../settings/search";
import {
  closeSettings,
  openSettings,
  prepareSettings,
  sections,
  sectionTitle,
} from "../settings/store";
import {
  type ActionItem,
  type Candidate,
  type CommandItem,
  type FileItem,
  filesOnly,
  foundIn,
  type Group,
  groupResults,
  type Item,
} from "./items";
import { forgetPictures, releasePictures } from "./pictures";
import { parentFolder } from "./place-text";

/** What is searched for. */
export interface Asked {
  text: string;
  conditions: Conditions;
  /** Looks inside files, and for nothing else. */
  contents: boolean;
}

interface CommandBar extends Asked {
  open: boolean;
  /** Grows each time that it is asked for, also while it is open. */
  calls: number;
  /** What `groups` belong to; `null` at the start, before anything is searched for. */
  shown: Asked | null;
  groups: readonly Group[];
  /** Everything that was found, also what the list has no room for. */
  total: number;
  /** Results are still on their way. */
  more: boolean;
  /** Not everything could be searched. */
  failed: boolean;
  /** The index is not complete yet, so something can be missing. */
  incomplete: boolean;
  /** Folders outside the index that could not be read. */
  skipped: number;
  /** Conditions in the text that are not understood. */
  ignored: readonly string[];
  /** What is to be known about all this. */
  notice: Notice | null;
  /** It takes long enough to say that a search is going on. */
  searching: boolean;
  /** `key` of the current item. */
  current: string | null;
  /** What has the keyboard instead of the field, if it belongs to the conditions. */
  focused: Focused;
  /** The current item was chosen with the arrow keys and stays when the results change. */
  chosen: boolean;
}

export const useCommandBar = create<CommandBar>(() => ({
  open: false,
  calls: 0,
  text: "",
  conditions: noConditions,
  contents: false,
  shown: null,
  groups: [],
  total: 0,
  more: false,
  failed: false,
  incomplete: false,
  skipped: 0,
  ignored: [],
  notice: null,
  searching: false,
  current: null,
  focused: null,
  chosen: false,
}));

const { getState, setState } = useCommandBar;

/** The first screens. Whoever wants to see more opens the results in a tab. */
const LIMIT = 40;
const HISTORY = 5;
const RECENT = 3;

/** Type, date and tags are enough to look for something. A folder alone is not. */
const isSearch = ({ text, conditions }: Omit<Asked, "contents">): boolean =>
  text.trim() !== "" || onlyFiles(conditions);

/** Whether the list still belongs to something else than what is asked for now. */
export const isBehind = ({ shown, ...now }: CommandBar): boolean =>
  isSearch(now) &&
  (shown?.text !== now.text ||
    shown.conditions !== now.conditions ||
    shown.contents !== now.contents);

/** Nothing could be searched, and there is nothing to choose from. */
export const isStopped = (bar: CommandBar): boolean =>
  bar.failed && !bar.searching && !bar.more && bar.groups.length === 0 && !isBehind(bar);

const PATIENCE_MS = Number.parseInt(tokens.delay.progress, 10);

const files = new SearchSession(1);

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
  if (getState().open && asked === null) showStart();
}

export function setup(): void {
  on("library.changed", ({ searches, recent }) => {
    if (searches || recent) void loadStart({ searches, recent });
  });
  // The window is more urgent.
  useIndex.subscribe(indexChanged);
  requestIdleCallback(() => void loadStart({ searches: true, recent: true }), { timeout: 2000 });
  // The dialog has to be in the page first.
  const { bar, within, contents } = startParams;
  if (bar !== null) requestAnimationFrame(() => openCommandBar({ text: bar, within, contents }));
}

const recentItem = ({ path, kind }: RecentItem): FileItem => ({
  kind: "file",
  key: `file:${path}`,
  path,
  name: folderName(path),
  type: kind,
  size: null,
  modifiedMs: null,
  method: null,
  highlights: [],
  excerpt: null,
});

/** Commands that lead somewhere, shown before anything is typed. */
const GO_TO = ["settings.open", "settings.shortcuts"];

/** Shown first when nothing was used yet, so that the first look says what the bar is for. */
const FIRST = ["frame.newTab", "frame.toggleSidebar"];

function startGroups(): Group[] {
  const candidates = readCandidates();
  const named = (ids: readonly string[]) =>
    ids.flatMap((id) => {
      const found = candidates.find((item) => item.kind === "command" && item.id === id);
      return found ? [{ ...found, highlights: [] }] : [];
    });
  const groups: Group[] = [
    {
      id: "history",
      items: history.map((text) => ({ kind: "history", key: `history:${text}`, text })),
    },
    { id: "recent", items: recent.map(recentItem) },
    { id: "goTo", items: named(GO_TO) },
  ];
  const { contents } = getState();
  if (contents) return groups.filter(({ id, items }) => id !== "goTo" && items.length > 0);
  if (history.length + recent.length === 0) groups.unshift({ id: "commands", items: named(FIRST) });
  return groups.filter(({ items }) => items.length > 0);
}

const titleOf = (id: string, part: string) => id.replace(".", `.${part}.`);

/** As much of a text field as `needsKey` asks for. */
const FIELD = { matches: (selector: string) => selector.includes("textarea") };

/** What can be found by name besides files. What can be done now differs each time. */
function readCandidates(): Candidate[] {
  const { translator } = useEnvironment.getState();
  const { t } = translator;
  const found = commands()
    .filter((command) => command.id !== "search.open" && command.enabled?.() !== false)
    .map((command): Candidate => {
      const title = t(titleOf(command.id, "command"));
      return {
        kind: "command",
        key: `command:${command.id}`,
        id: command.id,
        icon: command.icon,
        title,
        text: title,
        source: sourceOf(command.id),
        // One that the field needs for itself would do something else here.
        shortcut: shortcutsOf(command).find((shortcut) => !needsKey(FIELD, shortcut)),
      };
    });
  return [...found, ...settingsIn(translator)];
}

/** Kept while the bar is open. They change with the language. */
let settings: { translator: Translator; candidates: Candidate[] } | null = null;

function settingsIn(translator: Translator): Candidate[] {
  if (settings?.translator === translator) return settings.candidates;
  const { t } = translator;
  const pages = new Map(sections().map((page) => [page.id, page]));
  const found = candidatesOf([...pages.values()], translator).flatMap((each): Candidate[] => {
    const { section, entry, label, text } = each;
    const icon = pages.get(section)?.icon;
    if (!icon) return [];
    const key = `setting:${section}#${entry ?? ""}`;
    const page = entry === null ? null : t(sectionTitle(section));
    const hidden = text !== label;
    return [{ kind: "setting", key, section, entry, icon, title: label, page, text, hidden }];
  });
  settings = { translator, candidates: found };
  return found;
}

/** Parts of the interface whose commands move around. The others act on Windows or files. */
const NAVIGATION: ReadonlySet<string> = new Set(["frame", "folder", "home"]);

const sourceOf = (id: string): string =>
  NAVIGATION.has(id.split(".")[0] ?? "")
    ? "command-bar.sourceNavigation"
    : "command-bar.sourceSystem";

/** Nothing is being searched for. */
const DONE = {
  more: false,
  failed: false,
  incomplete: false,
  skipped: 0,
  ignored: [],
  notice: null,
  searching: false,
};

interface Opening {
  text?: string;
  /** The folder to search. */
  within?: string | null;
  /** Looks inside files. */
  contents?: boolean;
}

export function openCommandBar(opening: Opening = {}): void {
  const { text = "", within = null, contents = false } = opening;
  if (getState().open) {
    if (contents && isStopped(getState())) return;
    if (contents && !getState().contents) {
      // For what is in the field already.
      setContents(true);
      return;
    }
    if (text) setText(text);
    if (within !== null) setConditions({ within });
    setState(({ calls }) => ({ calls: calls + 1 }));
    return;
  }
  markDrawn("command-bar:open");
  // In a narrow window the sidebar floats above the page, and would stay above it.
  closeFloating();
  followTags();
  followIndex();
  // The files may have changed since the last time, and which settings there are.
  forgetPictures();
  settings = null;
  // Settings that are still being read would open above the bar.
  closeSettings();
  const conditions = { ...noConditions, within };
  const asked = { text, conditions, contents };
  setState(({ calls }) => ({ open: true, calls: calls + 1, ...asked, chosen: false }));
  if (text) {
    setState({ shown: null, groups: [], total: 0, current: null, ...DONE });
    void search();
  } else showStart();
}

export function closeCommandBar(): void {
  if (!getState().open) return;
  forget();
  releasePictures();
  // At once: as long as the dialog is open, nothing behind it can have the keyboard.
  flushSync(() => setState({ open: false }));
  // The dialog gives the keyboard back, unless what had it is gone.
  keepFocus();
}

/** Whatever is still on its way is not shown any more. */
function forget(): void {
  request++;
  asked = null;
  waiting = null;
  answered();
  files.cancel();
}

function showStart(): void {
  setState({ shown: null, total: 0, ...DONE, ...withCurrent(startGroups()) });
}

/** The first item is the current one, unless another one was chosen and is still there. */
function withCurrent(groups: readonly Group[]): Partial<CommandBar> {
  const { chosen, current } = getState();
  const items = itemsOf(groups);
  if (chosen && items.some(({ key }) => key === current)) return { groups };
  const [first] = items;
  // An action is not what was looked for, so Enter does not run one that nobody chose.
  return { groups, current: first && first.kind !== "action" ? first.key : null, chosen: false };
}

/** `composing`: an input method is still at work, and the text is not what is meant yet. */
export function setText(text: string, composing = false): void {
  // Closing also ends what an input method is composing.
  if (!getState().open) return;
  if (text !== getState().text) setState({ text, chosen: false });
  if (composing) return;
  if (text !== asked) update();
  else searchIfReady();
}

export function setConditions(change: Partial<Conditions>): void {
  const { open, conditions } = getState();
  if (!open) return;
  setState({ conditions: { ...conditions, ...change }, chosen: false });
  update();
}

export function setContents(contents: boolean): void {
  const now = getState();
  if (!now.open || now.contents === contents) return;
  setState({ contents, chosen: false });
  if (now.searching) goesOn();
  if (isSearch(getState())) void search();
  else showStart();
}

/** Shows what belongs to the text and the conditions now. */
function update(): void {
  if (isSearch(getState())) void search();
  else if (asked !== null) {
    forget();
    showStart();
  }
}

export const searchAgain = (): void => void search();

const queryFor = ({ text, conditions, contents }: Asked): Query => ({
  text,
  scope: contents ? "contents" : "names",
  filters: filtersOf(conditions),
  sort: "relevance",
  descending: false,
  collation: "pinyin",
  offset: 0,
  limit: LIMIT,
});

/** Grows with every search, so that late answers are recognised. */
let request = 0;
/** The text of the last search; `null` while the start is shown. */
let asked: string | null = null;
/** How the first result is opened as soon as it is known: Enter came before the results. */
let waiting: How | null = null;
/** Runs from the first search that has no answer yet, also while typing goes on. */
let patience: ReturnType<typeof setTimeout> | undefined;

/** Says so. That nothing has such a name tells nothing about what is inside files. */
function goesOn(): void {
  const { shown, contents, groups } = getState();
  const isOther = shown !== null && shown.contents !== contents && groups[0]?.id === "actions";
  setState({
    searching: true,
    ...(isOther && { shown: null, notice: null, groups: [], current: null }),
  });
}

function answered(): void {
  clearTimeout(patience);
  patience = undefined;
}

const SEARCH_ALL: ActionItem = {
  kind: "action",
  key: "action:searchAll",
  id: "searchAll",
  icon: GlobeHemisphereEast,
  shortcut: "Ctrl+Enter",
};

const searchContents = (): ActionItem => {
  const command = findCommand("search.contents");
  return {
    kind: "action",
    key: "action:searchContents",
    id: "searchContents",
    icon: FileMagnifyingGlass,
    shortcut: command && shortcutsOf(command)[0],
  };
};

const REMEDIES: { [K in Notice["kind"]]?: ActionItem["id"] } = {
  paused: "resume",
  failed: "rebuild",
};

/** What else can be done when nothing was found. */
function actionsFor({ text, conditions, contents }: Asked, notice: Notice | null): Group[] {
  const remedy = notice && REMEDIES[notice.kind];
  const items: ActionItem[] = [
    ...(remedy
      ? [
          {
            kind: "action",
            key: `action:${remedy}`,
            id: remedy,
            icon: NOTICE_ICONS[notice.kind],
            shortcut: undefined,
          } as const,
        ]
      : []),
    ...(conditions.within === null ? [] : [SEARCH_ALL]),
    ...(contents || text.trim() === "" ? [] : [searchContents()]),
  ];
  return items.length > 0 ? [{ id: "actions", items }] : [];
}

type Found = Pick<CommandBar, "failed" | "incomplete" | "skipped" | "more">;

/** Only one thing is said. What concerns this search alone comes first. */
function noticeFor({ failed, incomplete, skipped, more }: Found, within: string | null) {
  if (failed) return { kind: "stopped" } as const;
  if (skipped > 0 && !more) return { kind: "skipped", count: skipped } as const;
  const notice = indexNotice(useIndex.getState(), within);
  return notice ?? (incomplete ? ({ kind: "updating" } as const) : null);
}

/** The results and what is to be known about them, or what else can be done without any. */
function withResults(found: Found, asked: Asked, groups: readonly Group[]): Partial<CommandBar> {
  const next = noticeFor(found, asked.conditions.within);
  const before = getState().notice;
  // The same one is not drawn again.
  const notice = JSON.stringify(next) === JSON.stringify(before) ? before : next;
  const nothing = groups.length === 0 && !found.more && !found.failed;
  return { notice, ...withCurrent(nothing ? actionsFor(asked, notice) : groups) };
}

/** Something that the last search looks at was still being indexed, then or since then. */
let indexing = false;

const isIndexingNow = ({ conditions, contents }: Asked): boolean => {
  const { latest } = useIndex.getState();
  return !latest || isIndexing(latest, { within: conditions.within, contents });
};

/** The same search finds more once everything is indexed. */
function searchIfReady(): void {
  const state = getState();
  if (!state.open || !state.shown) return;
  if (isIndexingNow(state.shown)) indexing = true;
  else if (indexing && state.incomplete && !state.more && !isBehind(state)) void search();
}

function indexChanged(): void {
  const state = getState();
  const { shown, groups, notice } = state;
  if (!state.open || !shown) return;
  const change = withResults(state, shown, groups[0]?.id === "actions" ? [] : groups);
  if (change.notice !== notice) setState(change);
  searchIfReady();
}

/** Files and commands appear together: the order of the kinds depends on both. */
async function search(): Promise<void> {
  const { text, conditions, contents } = getState();
  const now: Asked = { text, conditions, contents };
  const mine = ++request;
  const since = performance.now();
  asked = text;
  waiting = null;
  indexing = isIndexingNow(now);
  patience ??= setTimeout(goesOn, PATIENCE_MS);
  // Each time anew: what can be done changes while a folder is being read behind the bar.
  const candidates = contents || onlyFiles(conditions) ? [] : readCandidates();
  let found: SearchResults | null = null;
  let matches: readonly TextMatch[] | null = null;
  let failed = false;
  const show = () => {
    if (mine !== request) return;
    const others = foundIn(candidates, matches ?? []);
    if (others.some(({ item }) => item.kind === "setting")) prepareSettings();
    const more = found?.more ?? false;
    const stopped = failed || (found?.error ?? null) !== null;
    const hits = found?.hits ?? [];
    // Without a text nothing matches better than the rest.
    const groups =
      text.trim() === ""
        ? filesOnly("files", hits)
        : contents
          ? filesOnly("contents", hits)
          : groupResults(hits, others);
    const incomplete = found?.incomplete ?? false;
    const skipped = found?.skipped ?? 0;
    if (!more) answered();
    setState({
      shown: now,
      total: (found?.total ?? 0) + others.length,
      more,
      ...(!more && { searching: false }),
      incomplete,
      skipped,
      ignored: found?.ignored ?? [],
      failed: stopped,
      ...withResults({ failed: stopped, incomplete, skipped, more }, now, groups),
    });
  };
  const [answer, texts] = await Promise.allSettled([
    files.run(queryFor(now), (later) => {
      found = later;
      if (!matches || mine !== request) return;
      show();
      searchIfReady();
    }),
    candidates.length > 0
      ? call("search.matchTexts", { text, candidates: candidates.map((item) => item.text) })
      : { matches: [] },
  ]);
  if (mine !== request) return;
  if (answer.status === "fulfilled") found ??= answer.value;
  matches = texts.status === "fulfilled" ? texts.value.matches : [];
  failed = answer.status === "rejected" || texts.status === "rejected";
  show();
  markDrawn("command-bar:results", since);
  const how: How | null = waiting;
  waiting = null;
  // With a part missing, the first result can be something else than what is meant.
  if (how && !getState().failed) runCurrent(how);
  // It can have become ready before the results came.
  if (mine === request) searchIfReady();
}

/** Moves the current item, around the ends. */
export function step(by: 1 | -1): void {
  const items = itemsOf(getState().groups);
  const at = items.findIndex(({ key }) => key === getState().current);
  const next = items.at((at < 0 && by < 0 ? by : at + by) % items.length);
  if (next) setState({ current: next.key, chosen: true });
}

export type How =
  /** Opens the file, runs the command. */
  | "open"
  /** Opens the folder that the file is in. */
  | "location";

/** With text that was not searched yet, waits for its results: they are what is meant. */
export function runCurrent(how: How = "open"): void {
  const state = getState();
  if (!state.chosen && isBehind(state)) {
    waiting = how;
    return;
  }
  if (isStopped(state)) {
    if (how === "open") searchAgain();
    return;
  }
  const item = currentItem();
  // Nothing was found there, so there is no place to open, whichever action is the current one.
  if (how === "location" && state.groups[0]?.id === "actions") {
    if (itemsOf(state.groups).includes(SEARCH_ALL)) run(SEARCH_ALL);
  } else if (item) run(item, how);
}

const record = (text: string) => call("library.recordSearch", { text }).catch(() => undefined);

/** The page has the keyboard again before anything happens there. */
function leave(): void {
  closeCommandBar();
  focusPage();
}

export function run(item: Item, how: How = "open"): void {
  if (item.kind === "action") {
    if (item.id === "searchAll") setConditions({ within: null });
    else if (item.id === "searchContents") setContents(true);
    else {
      const { notice } = getState();
      if (notice) remedyOf(notice, searchAgain)?.run();
    }
  } else if (item.kind === "history") {
    if (how === "open") setText(item.text);
  } else if (item.kind === "file") {
    const folder = parentFolder(item.path);
    // A drive is in no folder.
    if (how === "location" && !folder) return;
    // Short forms of commands would fill the history, and are typed faster than chosen there.
    const text = getState().shown?.text.trim();
    if (text) void record(text);
    leave();
    if (how === "location" && folder) navigate.to({ kind: "folder", path: folder });
    else openFile(item);
  } else if (how === "location") {
    // A command is nowhere.
  } else if (item.kind === "setting") {
    leave();
    openSettings(item.section, item.entry ?? undefined).catch(showError);
  } else if (item.id === "search.contents") {
    // The text was its name, and not what to look for.
    setText("");
    setContents(true);
  } else {
    leave();
    runCommand(item.id);
  }
}

function openFile({ path, type }: FileItem): void {
  if (type === "folder") navigate.to({ kind: "folder", path });
  else {
    call("shell.open", { items: [{ kind: "path", path }], app: null })
      .then(() => call("library.recordOpened", { paths: [path] }).catch(() => undefined))
      .catch(showError);
  }
}

/** Whether the text stands for this command. A word that its name contains can be meant as such. */
function isMeant({ key, title }: CommandItem): boolean {
  const state = getState();
  if (key !== state.current || isBehind(state)) return false;
  const [name, text] = [title.toLowerCase(), state.text.trim().toLowerCase()];
  return state.chosen || name === text || !name.includes(text);
}

/** Whether a command that runs from outside, while the bar is open, has this shortcut. */
export const isShortcut = (pressed: string): boolean =>
  commands().some((each) => each.overDialog?.() && shortcutsOf(each).includes(pressed));

/** The command in the list that has this shortcut. */
export const itemWithShortcut = (pressed: string): CommandItem | undefined =>
  itemsOf(getState().groups).find((item): item is CommandItem => {
    if (item.kind !== "command") return false;
    // Otherwise the text is what to look for: it is kept, and the command runs from outside.
    if (item.id === "search.contents" && !isMeant(item)) return false;
    const command = findCommand(item.id);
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
    if (getState().open && asked === null) showStart();
    showError(error);
  }
}
