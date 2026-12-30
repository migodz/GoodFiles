import type {
  IndexState,
  IndexStatus,
  MatchMethod,
  SearchFilters,
  SearchHit,
  SearchResults,
  SearchScope,
} from "@goodfiles/contracts";
import { GearSix } from "@phosphor-icons/react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("../settings/window", () => ({ SettingsWindow: () => null }));

vi.hoisted(() => {
  vi.stubGlobal("addEventListener", () => undefined);
  vi.stubGlobal("requestAnimationFrame", () => 0);
  vi.stubGlobal("requestIdleCallback", () => 0);
  vi.stubGlobal("document", { querySelector: () => null });
});

import { connect } from "../../core/bridge";
import { installFeatures } from "../../core/feature";
import { activeTab, placeOf } from "../../core/navigation";
import { useSettingsWindow } from "../settings/store";
import { pictureAsked, pictureSettled } from "./pictures";
import {
  closeCommandBar,
  itemsOf,
  openCommandBar,
  run,
  runCurrent,
  setConditions,
  setContents,
  setText,
  setup,
  step,
  useCommandBar,
} from "./store";

interface Request {
  id: number;
  method: string;
  params: {
    id: SearchResults["id"];
    text: string;
    items: { path: string }[];
    filters: SearchFilters;
    scope: SearchScope;
  };
}

let asked: Request[] = [];
let receive: (data: unknown) => void = () => undefined;
connect({
  send: (message) => asked.push(message as Request),
  start: (to) => {
    receive = to.message;
  },
});

setup();

const refresh = vi.fn();
let density = false;
let pageRead = () => {};
installFeatures([
  { id: "folder", commands: [{ id: "folder.refresh", run: refresh }] },
  {
    id: "test",
    settingsSections: [
      {
        id: "test.look",
        icon: GearSix,
        order: 1,
        entries: [{ id: "test.density", label: "test.density", shown: () => density }],
        load: () =>
          new Promise((resolve) => {
            pageRead = () => resolve({ default: () => null });
          }),
      },
    ],
  },
]);

const get = useCommandBar.getState;
const sent = (method: string) => asked.filter((request) => request.method === method);
const settle = () => new Promise((resolve) => setTimeout(resolve));
const names = () =>
  itemsOf(get().groups).map((item) =>
    item.kind === "file"
      ? item.name
      : item.kind === "history"
        ? item.text
        : item.kind === "action"
          ? item.id
          : item.title,
  );

const hit = (name: string, method: MatchMethod = "prefix"): SearchHit => ({
  path: `D:\\${name}`,
  name,
  kind: name.includes(".") ? "text" : "folder",
  size: 1,
  modifiedMs: 1,
  method,
  highlights: [{ start: 0, end: 1 }],
  excerpt: null,
});

const results = (request: Request, files: string[], more = false): SearchResults => ({
  id: request.params.id,
  hits: files.map((name) => hit(name)),
  total: files.length,
  elapsedMs: 1,
  more,
  incomplete: false,
  reading: null,
  skipped: 0,
  ignored: [],
  error: null,
});

const last = (method: string): Request => {
  const request = sent(method).at(-1);
  if (!request) throw new Error(`${method} was not asked`);
  return request;
};

async function answerFiles(files: string[], more = false, request = last("search.query")) {
  receive({ id: request.id, result: results(request, files, more) });
  await settle();
}
async function answerNames(matches: unknown[] = [], request = last("search.matchTexts")) {
  receive({ id: request.id, result: { matches } });
  await settle();
}

afterEach(() => {
  closeCommandBar();
  asked = [];
  refresh.mockClear();
});

test("files and commands appear together", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt"]);
  expect(names()).toEqual([]);
  await answerNames([{ candidate: 0, method: "fuzzy", highlights: [] }]);
  expect(names()).toEqual(["a.txt", "folder.command.refresh"]);
  expect(get().total).toBe(2);
});

test("late results of an earlier text are not shown", async () => {
  openCommandBar({ text: "a" });
  const [files, matches] = [last("search.query"), last("search.matchTexts")];
  setText("ab");
  await answerFiles(["ab.txt"]);
  await answerNames();
  await answerFiles(["a.txt"], false, files);
  await answerNames([], matches);
  expect(names()).toEqual(["ab.txt"]);
  expect(get().shown?.text).toBe("ab");
});

test("the old results stay until the new ones are there", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt"]);
  await answerNames();
  setText("ab");
  expect(names()).toEqual(["a.txt"]);
});

test("Enter waits for the results of what was typed", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt"]);
  await answerNames();
  setText("ab");
  runCurrent();
  expect(sent("shell.open")).toEqual([]);
  await answerFiles(["ab.txt"]);
  await answerNames();
  expect(last("shell.open").params.items).toEqual([{ kind: "path", path: "D:\\ab.txt" }]);
  expect(get().open).toBe(false);
});

test("an item that was chosen stays the current one while results arrive", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt", "ab.txt"], true);
  await answerNames();
  step(1);
  const { params } = last("search.query");
  const event = { ...results(last("search.query"), ["new.txt", "a.txt", "ab.txt"]), id: params.id };
  receive({ event: "search.resultsChanged", data: event });
  expect(get().current).toBe("file:D:\\ab.txt");
  // Typing starts at the first one again.
  setText("abc");
  await answerFiles(["new.txt", "ab.txt"]);
  await answerNames();
  expect(get().current).toBe("file:D:\\new.txt");
});

test("the arrow keys go around the ends", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["1.txt", "2.txt", "3.txt"]);
  await answerNames();
  step(-1);
  expect(get().current).toBe("file:D:\\3.txt");
  step(1);
  expect(get().current).toBe("file:D:\\1.txt");
});

test("nothing is searched while an input method is composing", () => {
  openCommandBar();
  setText("xiang'mu", true);
  expect(sent("search.query")).toEqual([]);
  expect(get().text).toBe("xiang'mu");
  setText("项目");
  expect(sent("search.query")).toHaveLength(1);
});

test("recent files that arrive while an input method is composing are shown", async () => {
  openCommandBar();
  setText("xiang", true);
  receive({ event: "library.changed", data: { recent: true, searches: false } });
  const items = [{ path: "D:\\a.txt", folder: false }];
  receive({ id: last("library.recent").id, result: { items } });
  await settle();
  expect(names()).toEqual(["a.txt"]);
});

test("each time that it opens, the first item is the current one", async () => {
  receive({ event: "library.changed", data: { recent: true, searches: false } });
  const items = ["a", "b"].map((name) => ({ path: `D:\\${name}.txt`, folder: false }));
  receive({ id: last("library.recent").id, result: { items } });
  await settle();
  openCommandBar();
  step(1);
  expect(get().current).toBe("file:D:\\b.txt");
  closeCommandBar();
  openCommandBar();
  expect(get().current).toBe("file:D:\\a.txt");
});

test("a composition that leads to the same text starts nothing", async () => {
  openCommandBar({ text: "a" });
  setText("ab", true);
  setText("a");
  expect(sent("search.query")).toHaveLength(1);
});

test("a failure keeps what was found, and says so", async () => {
  openCommandBar({ text: "r" });
  receive({ id: last("search.query").id, error: { code: "internal" } });
  await answerNames([{ candidate: 0, method: "prefix", highlights: [{ start: 0, end: 1 }] }]);
  expect(get().failed).toBe(true);
  expect(names()).toEqual(["folder.command.refresh"]);
});

test("a command runs after the bar has closed", async () => {
  openCommandBar({ text: "r" });
  await answerFiles([]);
  await answerNames([{ candidate: 0, method: "prefix", highlights: [{ start: 0, end: 1 }] }]);
  refresh.mockImplementation(() => expect(get().open).toBe(false));
  runCurrent();
  expect(refresh).toHaveBeenCalledOnce();
});

test("folders open here, and the location of a file is its folder", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["工作"]);
  await answerNames();
  runCurrent();
  expect(placeOf(activeTab())).toEqual({ kind: "folder", path: "D:\\工作" });
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt"]);
  await answerNames();
  runCurrent("location");
  expect(placeOf(activeTab())).toEqual({ kind: "folder", path: "D:\\" });
  expect(last("library.recordSearch").params.text).toBe("a");
});

test("Enter does not run what is left when a part of the search failed", async () => {
  openCommandBar({ text: "r" });
  runCurrent();
  receive({ id: last("search.query").id, error: { code: "internal" } });
  await answerNames([{ candidate: 0, method: "prefix", highlights: [{ start: 0, end: 1 }] }]);
  expect(refresh).not.toHaveBeenCalled();
  expect(get().open).toBe(true);
});

test("typing on after Enter opens nothing by itself", async () => {
  openCommandBar({ text: "a" });
  runCurrent();
  setText("ab");
  await answerFiles(["ab.txt"]);
  await answerNames();
  expect(sent("shell.open")).toEqual([]);
  expect(get().open).toBe(true);
});

test("a drive has no location to open", async () => {
  receive({ event: "library.changed", data: { recent: true, searches: false } });
  const items = [{ path: "D:\\", folder: true }];
  receive({ id: last("library.recent").id, result: { items } });
  await settle();
  openCommandBar();
  runCurrent("location");
  expect(get().open).toBe(true);
});

test("what an input method ends with after closing is not searched", async () => {
  openCommandBar();
  setText("x", true);
  closeCommandBar();
  setText("x");
  expect(sent("search.query")).toEqual([]);
  openCommandBar();
  setText("x");
  expect(sent("search.query")).toHaveLength(1);
});

test("only searches for files are remembered", async () => {
  openCommandBar({ text: "r" });
  await answerFiles([]);
  await answerNames([{ candidate: 0, method: "prefix", highlights: [{ start: 0, end: 1 }] }]);
  runCurrent();
  expect(sent("library.recordSearch")).toEqual([]);
});

test("a search that takes long says so until all results are there", async () => {
  vi.useFakeTimers();
  try {
    openCommandBar({ text: "a" });
    vi.advanceTimersByTime(299);
    expect(get().searching).toBe(false);
    vi.advanceTimersByTime(1);
    expect(get().searching).toBe(true);
  } finally {
    vi.useRealTimers();
  }
  await answerFiles(["a.txt"], true);
  await answerNames();
  expect(get().searching).toBe(true);
  receive({ event: "search.resultsChanged", data: results(last("search.query"), ["a.txt"]) });
  expect(get().searching).toBe(false);
});

test("typing on does not put off saying that a search takes long", () => {
  vi.useFakeTimers();
  try {
    openCommandBar({ text: "a" });
    vi.advanceTimersByTime(200);
    setText("ab");
    vi.advanceTimersByTime(100);
    expect(get().searching).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});

test("closing releases the pictures that are still being loaded", () => {
  openCommandBar();
  pictureAsked("https://thumb/1");
  pictureAsked("https://thumb/2");
  pictureSettled("https://thumb/1");
  closeCommandBar();
  expect(last("media.release").params).toEqual({ urls: ["https://thumb/2"] });
});

test("with a type, only files are searched, also without a text", async () => {
  openCommandBar();
  setConditions({ types: ["images"] });
  expect(last("search.query").params.filters.kinds).toEqual(["image"]);
  expect(sent("search.matchTexts")).toEqual([]);
  await answerFiles(["a.txt"]);
  expect(names()).toEqual(["a.txt"]);
  setConditions({ types: [] });
  expect(get().shown).toBeNull();
});

test("a folder alone is not a search", () => {
  openCommandBar({ within: "D:\\" });
  expect(sent("search.query")).toEqual([]);
  setText("a");
  expect(last("search.query").params.filters.within).toBe("D:\\");
});

test("Enter waits for the results of a condition that was just set", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["old.txt"]);
  await answerNames();
  setConditions({ within: "D:\\" });
  runCurrent();
  expect(sent("shell.open")).toEqual([]);
  await answerFiles(["new.txt"]);
  await answerNames();
  expect(last("shell.open").params.items[0]?.path).toBe("D:\\new.txt");
});

test("clearing the text keeps the conditions, opening again does not", async () => {
  openCommandBar({ text: "a", within: "D:\\" });
  setText("");
  expect(get().conditions.within).toBe("D:\\");
  closeCommandBar();
  openCommandBar();
  expect(get().conditions.within).toBeNull();
});

test("nothing found in a folder offers all locations, and Enter alone does not run it", async () => {
  openCommandBar({ text: "a", within: "D:\\" });
  await answerFiles([]);
  await answerNames();
  expect(names()).toEqual(["searchAll", "searchContents"]);
  expect(get().current).toBeNull();
  runCurrent();
  expect(get().conditions.within).toBe("D:\\");
  runCurrent("location");
  expect(get().conditions.within).toBeNull();
  expect(last("search.query").params).toMatchObject({ text: "a", filters: { within: null } });
  await answerFiles([]);
  await answerNames();
  expect(names()).toEqual(["searchContents"]);
});

test("the arrow keys choose an action from either end", async () => {
  openCommandBar({ text: "a", within: "D:\\" });
  await answerFiles([]);
  await answerNames();
  step(-1);
  expect(get().current).toBe("action:searchContents");
  step(1);
  expect(get().current).toBe("action:searchAll");
  runCurrent();
  expect(get().conditions.within).toBeNull();
});

const candidates = () =>
  (sent("search.matchTexts").at(-1)?.params as { candidates?: string[] } | undefined)?.candidates;

test("a setting that is there now can be found the next time", () => {
  openCommandBar({ text: "a" });
  expect(candidates()).not.toContain("test.density");
  closeCommandBar();
  density = true;
  openCommandBar({ text: "a" });
  expect(candidates()).toContain("test.density");
});

test("settings that are still being read do not open above the bar", async () => {
  openCommandBar();
  const item = { kind: "setting", key: "a", section: "test.look", entry: null } as const;
  run({ ...item, icon: GearSix, title: "", page: null, highlights: [] });
  await settle();
  openCommandBar();
  pageRead();
  await settle();
  expect(useSettingsWindow.getState().open).toBe(false);
  closeCommandBar();
  // Without the bar they do.
  run({ ...item, icon: GearSix, title: "", page: null, highlights: [] });
  await settle();
  expect(useSettingsWindow.getState().open).toBe(true);
});

test("inside files, neither names nor commands are searched", async () => {
  openCommandBar({ text: "a", contents: true });
  expect(last("search.query").params.scope).toBe("contents");
  expect(sent("search.matchTexts")).toEqual([]);
  await answerFiles(["a.txt"]);
  expect(get().groups.map(({ id }) => id)).toEqual(["contents"]);
  setContents(false);
  expect(last("search.query").params.scope).toBe("names");
  expect(sent("search.matchTexts")).toHaveLength(1);
});

test("the open bar looks inside files for the same text, with the same conditions", () => {
  openCommandBar({ text: "a", within: "D:\\" });
  openCommandBar({ contents: true });
  const { text, scope, filters } = last("search.query").params;
  expect([text, scope, filters.within]).toEqual(["a", "contents", "D:\\"]);
});

test("Enter waits for the results from inside files", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["name.txt"]);
  await answerNames();
  setContents(true);
  runCurrent();
  expect(sent("shell.open")).toEqual([]);
  await answerFiles(["inside.txt"]);
  expect(last("shell.open").params.items[0]?.path).toBe("D:\\inside.txt");
});

test("nothing found inside files offers no other way", async () => {
  openCommandBar({ text: "a", contents: true });
  await answerFiles([]);
  expect(names()).toEqual([]);
});

test("Ctrl Enter means all locations, whichever action is the current one", async () => {
  openCommandBar({ text: "a", within: "D:\\" });
  await answerFiles([]);
  await answerNames();
  step(-1);
  runCurrent("location");
  expect([get().contents, get().conditions.within]).toEqual([false, null]);
  await answerFiles([]);
  await answerNames();
  step(1);
  runCurrent("location");
  expect(get().contents).toBe(false);
});

test("what was chosen by name does not stay when looking inside files", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["first.txt", "both.txt"]);
  await answerNames();
  step(1);
  setContents(true);
  await answerFiles(["inside.txt", "both.txt"]);
  runCurrent();
  expect(last("shell.open").params.items[0]?.path).toBe("D:\\inside.txt");
});

test("asked for what it does already, it starts nothing", async () => {
  openCommandBar();
  setConditions({ types: ["images"] });
  await answerFiles(["a.jpg", "b.jpg"]);
  step(1);
  setContents(false);
  expect(sent("search.query")).toHaveLength(1);
  expect(get().current).toBe("file:D:\\b.jpg");
});

test("without a text, the files are not said to contain something", async () => {
  openCommandBar({ contents: true });
  setConditions({ types: ["images"] });
  await answerFiles(["a.jpg"]);
  expect(get().groups.map(({ id }) => id)).toEqual(["files"]);
});

const indexIs = (state: IndexState, more: Partial<IndexStatus> = {}) => {
  const location = { path: "D:\\", enabled: true, state, items: 1, progress: null };
  receive({
    event: "search.indexStatusChanged",
    data: {
      locations: [{ ...location, updatedMs: 1, checkMinutes: null, partOf: null }],
      excluded: [],
      pendingContents: 0,
      paused: false,
      diskBytes: 1,
      ...more,
    } satisfies IndexStatus,
  });
};

test("the state of the index is followed while results are shown", async () => {
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt", "b.txt"]);
  await answerNames();
  expect(get().notice).toBeNull();
  step(1);
  indexIs("failed");
  expect(get().notice).toEqual({ kind: "failed", paths: ["D:\\"] });
  expect(get().current).toBe("file:D:\\b.txt");
  indexIs("ready");
  expect(get().notice).toBeNull();
  // The results were complete.
  expect(sent("search.query")).toHaveLength(1);
});

test("incomplete results are looked for again when the index is ready", async () => {
  vi.useFakeTimers();
  indexIs("building");
  vi.advanceTimersByTime(300);
  vi.useRealTimers();
  openCommandBar({ text: "a" });
  const request = last("search.query");
  receive({
    id: request.id,
    result: { ...results(request, ["a.txt", "b.txt"]), incomplete: true },
  });
  await answerNames();
  expect(get().notice).toEqual({ kind: "updating" });
  step(1);
  indexIs("building");
  expect(sent("search.query")).toHaveLength(1);
  indexIs("ready");
  expect(sent("search.query")).toHaveLength(2);
  // Until then nothing changes, and what was chosen stays.
  expect(names()).toEqual(["a.txt", "b.txt"]);
  await answerFiles(["new.txt", "a.txt", "b.txt"]);
  await answerNames();
  expect(names()).toEqual(["new.txt", "a.txt", "b.txt"]);
  expect(get().current).toBe("file:D:\\b.txt");
});

/** The same files, some of them still missing. */
const answerIncomplete = async (more = false) => {
  const request = last("search.query");
  const found = { ...results(request, ["a.txt"], more), incomplete: true };
  receive({ id: request.id, result: found });
  await answerNames();
  return found;
};

test("the search goes on when the index was ready before its results came", async () => {
  indexIs("building");
  openCommandBar({ text: "a" });
  indexIs("ready");
  await answerIncomplete();
  expect(sent("search.query")).toHaveLength(2);
  closeCommandBar();
  asked = [];
  indexIs("building");
  openCommandBar({ text: "a" });
  const found = await answerIncomplete(true);
  indexIs("ready");
  expect(sent("search.query")).toHaveLength(1);
  receive({ event: "search.resultsChanged", data: { ...found, more: false } });
  expect(sent("search.query")).toHaveLength(2);
});

test("Enter before the results opens the first one, also when the search goes on", async () => {
  indexIs("building");
  openCommandBar({ text: "a" });
  runCurrent();
  indexIs("ready");
  await answerIncomplete();
  expect(useCommandBar.getState().open).toBe(false);
  expect(sent("shell.open")).toHaveLength(1);
});

test("while something else is typed, the search before is not repeated", async () => {
  indexIs("building");
  openCommandBar({ text: "a" });
  await answerIncomplete();
  setText("ab", true);
  indexIs("ready");
  expect(sent("search.query")).toHaveLength(1);
  setText("a");
  expect(sent("search.query")).toHaveLength(2);
});

test("a search is repeated once, and not at each change", async () => {
  for (const state of ["failed", "offline", "ready"] as const) {
    indexIs("building");
    openCommandBar({ text: "a" });
    await answerIncomplete();
    for (let i = 0; i < 3; i++) indexIs(state);
    expect(sent("search.query")).toHaveLength(2);
    await answerIncomplete();
    for (let i = 0; i < 3; i++) indexIs(state);
    expect(sent("search.query")).toHaveLength(2);
    closeCommandBar();
    asked = [];
  }
});

test("an update that is over at once is not mentioned", async () => {
  indexIs("ready");
  openCommandBar({ text: "a" });
  await answerFiles(["a.txt"]);
  await answerNames();
  vi.useFakeTimers();
  indexIs("updating");
  vi.advanceTimersByTime(299);
  expect(get().notice).toBeNull();
  indexIs("ready");
  vi.advanceTimersByTime(1000);
  expect(get().notice).toBeNull();
  indexIs("updating");
  vi.advanceTimersByTime(300);
  expect(get().notice).toEqual({ kind: "updating" });
  indexIs("ready");
  vi.useRealTimers();
});

test("nothing found offers what can be done about the index first", async () => {
  indexIs("ready", { paused: true });
  openCommandBar({ text: "a" });
  await answerFiles([]);
  await answerNames();
  expect(names()).toEqual(["resume", "searchContents"]);
  step(1);
  runCurrent();
  expect(last("search.pauseIndexing").params).toEqual({ paused: false });
  indexIs("ready");
  expect(names()).toEqual(["searchContents"]);
});

test("a folder outside the index says so, and then what could not be read", async () => {
  indexIs("ready");
  openCommandBar({ text: "a", within: "E:\\" });
  const request = last("search.query");
  const found = results(request, ["a.txt"], true);
  receive({ id: request.id, result: { ...found, skipped: 2 } });
  await answerNames();
  expect(get().notice).toEqual({ kind: "notIndexed", folder: "E:\\" });
  receive({ event: "search.resultsChanged", data: { ...found, more: false, skipped: 2 } });
  expect(get().notice).toEqual({ kind: "skipped", count: 2 });
  receive({
    event: "search.resultsChanged",
    data: { ...found, more: false, skipped: 2, error: { code: "timeout" } },
  });
  expect(get().notice).toEqual({ kind: "stopped" });
});

test("Enter tries again when nothing could be searched", async () => {
  openCommandBar({ text: "a" });
  const fail = async () => {
    for (const method of ["search.query", "search.matchTexts"]) {
      receive({ id: last(method).id, error: { code: "internal" } });
    }
    await settle();
  };
  await fail();
  runCurrent("location");
  openCommandBar({ contents: true });
  expect([sent("search.query").length, get().contents]).toEqual([1, false]);
  runCurrent();
  expect(sent("search.query")).toHaveLength(2);
});
