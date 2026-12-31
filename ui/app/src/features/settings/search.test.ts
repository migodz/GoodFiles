import { GearSix } from "@phosphor-icons/react";
import { expect, test } from "vitest";
import type { SettingsSection } from "../../core/feature";
import { candidatesOf, plainMatches, resultsOf } from "./search";

const messages: Record<string, string> = {
  "settings.settings.appearance": "Appearance",
  "settings.appearance": "Looks",
  "settings.appearance.theme.title": "Theme",
  "settings.appearance.language.title": "Language",
  "settings.appearance.language.description": "Changes the appearance right away.",
};
const text = { t: (key: string) => messages[key] ?? key, has: (key: string) => key in messages };

const section = (entries: SettingsSection["entries"] = []): SettingsSection => ({
  id: "settings.appearance",
  icon: GearSix,
  order: 1,
  load: () => Promise.reject(new Error("Not read here")),
  entries,
});
const entry = (id: string) => ({ id, label: `${id}.title`, description: `${id}.description` });

test("pages, names and explanations can be found", () => {
  const found = candidatesOf(
    [section([entry("settings.appearance.theme"), entry("settings.appearance.language")])],
    text,
  );
  expect(found.map((candidate) => candidate.text)).toEqual([
    "Appearance",
    "Theme",
    "Language",
    "Changes the appearance right away.",
  ]);
  expect(found.map((candidate) => candidate.label)).toEqual([
    "Appearance",
    "Theme",
    "Language",
    "Language",
  ]);
});

test("what a page does not show now cannot be found", () => {
  const hidden = { ...entry("settings.appearance.theme"), shown: () => false };
  expect(candidatesOf([section([hidden])], text)).toHaveLength(1);
});

test("a setting appears once, marked in its name", () => {
  const candidates = candidatesOf([section([entry("settings.appearance.language")])], text);
  const range = (start: number, end: number) => [{ start, end }];
  const results = resultsOf(candidates, [
    { candidate: 2, highlights: range(12, 22) },
    { candidate: 0, highlights: range(0, 10) },
    { candidate: 1, highlights: range(0, 3) },
  ]);
  expect(results).toEqual([
    {
      section: "settings.appearance",
      entry: "settings.appearance.language",
      label: "Language",
      highlights: range(0, 3),
      instead: null,
    },
    {
      section: "settings.appearance",
      entry: null,
      label: "Appearance",
      highlights: range(0, 10),
      instead: null,
    },
  ]);
});

test("a match in the name goes before one in an explanation", () => {
  const candidates = candidatesOf(
    [section([entry("settings.appearance.language"), entry("settings.appearance.theme")])],
    text,
  );
  const highlights = [{ start: 0, end: 1 }];
  const results = resultsOf(candidates, [
    { candidate: 2, highlights },
    { candidate: 3, highlights },
  ]);
  expect(results.map(({ label }) => label)).toEqual(["Theme", "Language"]);
});

test("without one in the name, a result says what matches", () => {
  const own = {
    ...entry("settings.appearance.language"),
    group: "settings.appearance",
    choices: ["settings.appearance.theme.title"],
  };
  const candidates = candidatesOf([section([own])], text);
  const highlights = [{ start: 0, end: 1 }];
  const instead = (...matches: number[]) =>
    resultsOf(
      candidates,
      matches.map((candidate) => ({ candidate, highlights })),
    ).map((result) => result.instead?.text);
  // After the page and the name: a choice, the group, the explanation.
  expect(instead(4, 3, 2)).toEqual(["Theme"]);
  expect(instead(4, 3)).toEqual(["Looks"]);
  expect(instead(4)).toEqual(["Changes the appearance right away."]);
  expect(instead(4, 1)).toEqual([undefined]);
  expect(resultsOf(candidates, [{ candidate: 4, highlights }])).toMatchObject([
    { label: "Language", highlights: [], instead: { highlights } },
  ]);
});

test("without the host, letters match in either case", () => {
  expect(plainMatches("LANG", ["Theme", "Language"])).toEqual([
    { candidate: 1, highlights: [{ start: 0, end: 4 }] },
  ]);
});
