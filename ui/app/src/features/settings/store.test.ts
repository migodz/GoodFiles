import { GearSix } from "@phosphor-icons/react";
import { beforeEach, expect, test, vi } from "vitest";
import { installFeatures } from "../../core/feature";
import { useNotices } from "../../core/notice";
import { closeSettings, openSettings, showSection, useSettingsWindow } from "./store";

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
  useSettingsWindow.setState({ open: false, section: null, target: null, query: "", pages: {} });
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
  expect(useNotices.getState().notices).toHaveLength(0);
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
