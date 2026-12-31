import type { ErrorCode, Integration } from "@goodfiles/contracts";
import { beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { useLocations } from "../../core/locations";
import { useNotices } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { useFirstUse } from "./first-use";
import { choose, finish, goTo, prepare, switchLocation, useOnboarding } from "./store";

vi.mock("../settings/window", () => ({ SettingsWindow: () => null }));

const location = (kind: string, path: string, online = true) => ({
  kind,
  path,
  label: path,
  online,
});

interface Request {
  id: number;
  method: string;
  params: { values?: Record<string, unknown> };
}
let sent: Request[] = [];
let refused: Partial<Record<string, ErrorCode>> = {};
let receive: Parameters<Transport["start"]>[0];
const answers: Record<string, unknown> = {
  "shell.quickAccess": { paths: ["D:\\Work", "D:\\Pictures"] },
  "library.favorites": { items: [{ path: "d:\\pictures", folder: true }] },
  "search.indexStatus": {
    locations: [
      { path: "c:\\", enabled: false },
      { path: "E:\\Old", enabled: true },
    ],
    excluded: ["C:\\Secret"],
  },
  "search.estimateIndexing": { minutes: [1, null, 12] },
  "ai.status": { local: { state: "notInstalled", downloadBytes: 1 } },
};
const settled = () => new Promise((resolve) => setTimeout(resolve));
const asked = (method: string) => sent.filter((each) => each.method === method);
const said = () => useNotices.getState().notices.map(({ text, detail }) => [text, detail]);
const initial = useOnboarding.getState();

beforeEach(() => {
  sent = [];
  refused = {};
  connect({
    start: (to) => {
      receive = to;
    },
    send: (message) => {
      const request = message as Request;
      sent.push(request);
      const { id, method } = request;
      const code = refused[method];
      queueMicrotask(() =>
        receive.message(code ? { id, error: { code } } : { id, result: answers[method] ?? {} }),
      );
    },
  });
  useNotices.setState({ notices: [] });
  useOnboarding.setState(initial, true);
  useFirstUse.setState({ open: true });
  useLocations.setState({
    items: [
      location("fixed", "C:\\"),
      location("fixed", "D:\\"),
      location("removable", "F:\\"),
      location("optical", "G:\\"),
      location("network", "\\\\nas\\studio"),
      location("network", "\\\\old\\gone", false),
    ] as never,
    loaded: true,
    error: null,
  });
});

test("Windows changes with one request, only when it was asked for and all steps are done", async () => {
  useOnboarding.setState({ defaultManager: true });
  finish(true);
  await settled();
  const both: Integration = { defaultFileManager: true, startWithWindows: true };
  expect(asked("shell.setIntegration").map(({ params }) => params)).toEqual([both]);
});

test("without the switch, nothing in Windows changes", async () => {
  finish(true);
  await settled();
  expect(asked("shell.setIntegration")).toEqual([]);
});

test("skipping does not change Windows, whatever was switched on before", async () => {
  useOnboarding.setState({ defaultManager: true });
  finish(false);
  await settled();
  expect(asked("shell.setIntegration")).toEqual([]);
  expect(asked("settings.set").map(({ params }) => params.values)).toEqual([
    { "onboarding.done": true },
  ]);
  expect(useFirstUse.getState().open).toBe(false);
});

test("nothing takes effect before the end", async () => {
  const stop = prepare();
  useOnboarding.setState({ defaultManager: true, ai: "local" });
  switchLocation("D:\\", false);
  goTo(3);
  await settled();
  stop();
  expect(
    sent.map(({ method }) => method).filter((method) => /\.(set|install)/.test(method)),
  ).toEqual([]);
});

test("pressing twice finishes once", async () => {
  finish(true);
  finish(false);
  await settled();
  expect(asked("settings.set")).toHaveLength(1);
  expect(asked("search.setLocations")).toHaveLength(1);
});

test("drives are indexed, network locations only on demand, and the rest stays as it was", async () => {
  switchLocation("D:\\", false);
  switchLocation("\\\\nas\\studio", true);
  finish(true);
  await settled();
  expect(asked("search.setLocations")[0]?.params).toEqual({
    locations: [
      { path: "C:\\", enabled: true },
      { path: "D:\\", enabled: false },
      { path: "\\\\nas\\studio", enabled: true },
      { path: "E:\\Old", enabled: true },
    ],
    excluded: ["C:\\Secret"],
  });
});

test("locations that are still being read are waited for", async () => {
  const { items } = useLocations.getState();
  useLocations.setState({ items: [], loaded: false });
  finish(false);
  await settled();
  expect(asked("search.setLocations")).toEqual([]);
  useLocations.setState({ items, loaded: true });
  await settled();
  expect(asked("search.setLocations")).toHaveLength(1);
});

test("folders are added after the favourites, each only once", async () => {
  finish(true);
  await settled();
  expect(asked("library.setFavorites")[0]?.params).toEqual({ paths: ["d:\\pictures", "D:\\Work"] });
});

test("folders are not imported when that is switched off", async () => {
  useOnboarding.setState({ importFolders: false });
  finish(true);
  await settled();
  expect(asked("library.setFavorites")).toEqual([]);
});

test("the local model is downloaded only when it was chosen and is not there", async () => {
  finish(true);
  await settled();
  expect(asked("ai.installLocal")).toEqual([]);
  useFirstUse.setState({ open: true });
  useOnboarding.setState({ ai: "local" });
  finish(true);
  await settled();
  expect(asked("ai.installLocal")).toHaveLength(1);
  useFirstUse.setState({ open: true });
  useOnboarding.setState({ aiStatus: { local: { state: "installed", bytes: 1 } } as never });
  finish(true);
  await settled();
  expect(asked("ai.installLocal")).toHaveLength(1);
});

test("what fails says why and can be tried again, and the rest is done", async () => {
  refused = { "shell.setIntegration": "accessDenied" };
  useOnboarding.setState({ defaultManager: true });
  finish(true);
  await settled();
  expect(said()).toEqual([["onboarding.defaultManagerFailed", "error.accessDenied"]]);
  expect(asked("search.setLocations")).toHaveLength(1);
  refused = {};
  await useNotices.getState().notices[0]?.action?.run();
  expect(asked("shell.setIntegration")).toHaveLength(2);
});

test("an estimate that is missing is not one that is still to come", async () => {
  const items = ["H:\\", "I:\\"].map((path) => location("fixed", path)) as never;
  const stop = prepare();
  useLocations.setState({ items });
  // News of the free space is no reason to ask again.
  useLocations.setState({ items: [...items] as never });
  expect(useOnboarding.getState().minutes).toEqual({});
  await settled();
  stop();
  const about = asked("search.estimateIndexing");
  expect(about.at(-1)?.params).toEqual({ paths: ["H:\\", "I:\\"] });
  expect(about.filter(({ params }) => JSON.stringify(params).includes("H:"))).toHaveLength(1);
  expect(useOnboarding.getState().minutes).toEqual({ "H:\\": 1, "I:\\": null });
});

test("the first choice also stores that the first use is not over", async () => {
  useSettings.setState({ "settings.theme": "system" });
  choose("settings.theme", "dark");
  choose("settings.theme", "light");
  await settled();
  expect(asked("settings.set").map(({ params }) => params.values)).toEqual([
    { "onboarding.done": false },
    { "settings.theme": "dark" },
    { "settings.theme": "light" },
  ]);
});
