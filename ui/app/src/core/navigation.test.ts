import { beforeEach, expect, test } from "vitest";
import { navigate, placeOf, setStartPlace, useNavigation } from "./navigation";

const start = useNavigation.getState();
const active = () => {
  const { tabs, active } = useNavigation.getState();
  const tab = tabs.find((item) => item.id === active);
  return tab && placeOf(tab);
};
const folder = (path: string) => ({ kind: "folder" as const, path });

beforeEach(() => useNavigation.setState(start, true));

test("going back and then elsewhere drops what was ahead", () => {
  navigate.to(folder("D:\\A"));
  navigate.to(folder("D:\\B"));
  navigate.go(-1);
  expect(active()).toEqual(folder("D:\\A"));
  navigate.to(folder("D:\\C"));
  navigate.go(1);
  expect(active()).toEqual(folder("D:\\C"));
  navigate.go(-9);
  expect(active()).toEqual({ kind: "home" });
});

test("opening the same place twice adds one step", () => {
  navigate.to(folder("D:\\A"));
  navigate.to(folder("D:\\A"));
  navigate.go(-1);
  expect(active()).toEqual({ kind: "home" });
});

test("closing the active tab shows its neighbour, and the last tab stays", () => {
  navigate.openTab(folder("D:\\A"));
  navigate.openTab(folder("D:\\B"));
  navigate.closeTab();
  expect(active()).toEqual(folder("D:\\A"));
  navigate.closeTab();
  navigate.closeTab();
  expect(useNavigation.getState().tabs).toHaveLength(1);
  expect(active()).toEqual({ kind: "home" });
});

test("without a home page, tabs start at the first location", () => {
  navigate.to(folder("D:\\A"));
  setStartPlace(folder("C:\\"));
  navigate.go(-1);
  expect(active()).toEqual(folder("C:\\"));
  navigate.openTab();
  expect(active()).toEqual(folder("C:\\"));
  setStartPlace({ kind: "home" });
});

test("stepping through the tabs goes around the ends", () => {
  navigate.openTab(folder("D:\\A"));
  navigate.step(1);
  expect(active()).toEqual({ kind: "home" });
  navigate.step(-1);
  expect(active()).toEqual(folder("D:\\A"));
});

test("every step is an object of its own", () => {
  const place = folder("D:\\A");
  setStartPlace(folder("C:\\"));
  navigate.to(place);
  navigate.openTab(place);
  navigate.openTab();
  navigate.openTab();
  const steps = useNavigation.getState().tabs.flatMap((tab) => tab.history);
  expect(steps).toHaveLength(5);
  expect(new Set(steps).size).toBe(5);
  setStartPlace({ kind: "home" });
});
