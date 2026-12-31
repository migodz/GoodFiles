import { GearSix } from "@phosphor-icons/react";
import { beforeEach, expect, test, vi } from "vitest";
import { installFeatures } from "../../core/feature";
import { useNotices } from "../../core/notice";
import {
  appsSection,
  closeSettings,
  closeSubpage,
  openApps,
  openSettings,
  openSubpage,
  PANEL,
  showSection,
  useSettingsWindow,
} from "./store";

vi.mock("./window", () => ({ SettingsWindow: () => null }));

const Page = () => null;
/** Reads the second page as a slow or broken disk does. */
let second: () => Promise<{ default: typeof Page }>;
const state = useSettingsWindow.getState;
const settled = () => new Promise((resolve) => setTimeout(resolve));

beforeEach(() => {
  const icon = GearSix;
  const first = async () => ({ default: Page });
  second = first;
  installFeatures([
    {
      id: "test",
      settingsSections: [
        { id: "test.first", icon, order: 1, load: first },
        { id: "test.second", icon, order: 2, load: () => second() },
      ],
    },
  ]);
  useSettingsWindow.setState({ open: false, section: null, target: null, subpage: null });
  useSettingsWindow.setState({ query: "", pages: {} });
  useNotices.setState({ notices: [] });
});

test("the settings open at the page that was asked for, then where they were", async () => {
  await openSettings("test.second", "test.second.size");
  expect(state()).toMatchObject({ open: true, section: "test.second" });
  expect(state().target).toEqual({ id: "test.second.size" });
  closeSettings();
  await openSettings();
  expect(state()).toMatchObject({ open: true, section: "test.second", target: null });
});

test("a page that is read slowly does not open settings that were closed", async () => {
  let arrive = () => {};
  second = () =>
    new Promise((resolve) => {
      arrive = () => resolve({ default: Page });
    });
  const opened = openSettings("test.second");
  await settled();
  closeSettings();
  arrive();
  await opened;
  expect(state().open).toBe(false);
});

test("a page that cannot be read says so when it is chosen, and is read again", async () => {
  second = () => Promise.reject(new Error("Not there"));
  await openSettings("test.first");
  // Nobody has asked for it yet.
  expect(useNotices.getState().notices).toEqual([]);
  showSection("test.second");
  await settled();
  expect(state().section).toBe("test.second");
  expect(useNotices.getState().notices).toHaveLength(1);
  second = async () => ({ default: Page });
  showSection("test.first");
  showSection("test.second");
  await settled();
  expect(state().pages["test.second"]).toBe(Page);
});

const button = {} as HTMLElement;
const activity = { title: "test.activity", load: async () => ({ default: Page }) };

test("a page below another one goes when any page is chosen", async () => {
  await openSettings("test.first");
  await openSubpage(activity, button);
  const subpage = { title: "test.activity", Page, from: button };
  expect(state()).toMatchObject({ section: "test.first", subpage });
  closeSubpage();
  expect(state().subpage).toBeNull();
  await openSubpage(activity, button);
  showSection("test.first");
  expect(state().subpage).toBeNull();
  await openSubpage(activity, button);
  // From the search.
  await openSettings("test.first", "test.first.size");
  expect(state()).toMatchObject({ subpage: null, target: { id: "test.first.size" } });
  // While the window fades out, nothing changes in it.
  await openSubpage(activity, button);
  closeSettings();
  expect(state().subpage).not.toBeNull();
  await openSettings();
  expect(state().subpage).toBeNull();
});

test("a page below another one that is read slowly does not come too late", async () => {
  await openSettings("test.first");
  for (const leave of [() => showSection("test.second"), closeSettings]) {
    let arrive = () => {};
    const load = () =>
      new Promise<{ default: typeof Page }>((resolve) => {
        arrive = () => resolve({ default: Page });
      });
    const opened = openSubpage({ ...activity, load }, button);
    leave();
    arrive();
    await opened;
    expect(state().subpage).toBeNull();
  }
});

test("the page about applications is found once a feature has one", async () => {
  expect(appsSection()).toBeUndefined();
  await openApps();
  expect(state().open).toBe(false);
  const icon = GearSix;
  const load = async () => ({ default: Page });
  const section = { id: "mcp.settings", icon, order: 220, load };
  installFeatures([{ id: "mcp", settingsSections: [section] }]);
  await openApps();
  expect(state()).toMatchObject({ open: true, section: "mcp.settings", target: { id: PANEL } });
  const apps = "mcp.settings.apps";
  const entries = [{ id: apps, label: apps }];
  installFeatures([{ id: "mcp", settingsSections: [{ ...section, entries }] }]);
  await openApps();
  expect(state().target).toEqual({ id: apps });
  // A page whose rows are all left out is not there either.
  const hidden = [{ id: apps, label: apps, shown: () => false }];
  installFeatures([{ id: "mcp", settingsSections: [{ ...section, entries: hidden }] }]);
  expect(appsSection()).toBeUndefined();
});
