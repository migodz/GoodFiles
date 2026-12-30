import type { Translator } from "@goodfiles/i18n";
import { expect, test, vi } from "vitest";
import { commandEntry, tidyEntries } from "./command-items";
import { installFeatures } from "./feature";

const t = ((key: string) => key) as Translator["t"];
const entry = (id: string) => ({ id, label: id });

test("an entry follows its command", () => {
  const run = vi.fn();
  let enabled = true;
  installFeatures([
    {
      id: "folder",
      commands: [
        { id: "folder.copy", shortcuts: ["Ctrl+C"], enabled: () => enabled, watch: [], run },
      ],
    },
  ]);
  const copy = commandEntry("folder.copy", t);
  expect(copy).toMatchObject({
    label: "folder.command.copy",
    shortcut: "Ctrl+C",
    disabled: false,
  });
  copy.onSelect?.();
  expect(run).toHaveBeenCalledOnce();
  enabled = false;
  expect(commandEntry("folder.copy", t, { label: "Copy" })).toMatchObject({
    label: "Copy",
    disabled: true,
  });
  // Another part of the program provides it, and is not there.
  expect(commandEntry("ai.ask", t).disabled).toBe(true);
});

test("dividers and headings go when nothing is left between them", () => {
  const heading = { heading: "Sort by" };
  expect(
    tidyEntries([
      "divider",
      entry("a"),
      "divider",
      null,
      "divider",
      heading,
      false,
      "divider",
      entry("b"),
      "divider",
    ]),
  ).toEqual([entry("a"), "divider", entry("b")]);
  expect(tidyEntries([heading, entry("a")])).toEqual([heading, entry("a")]);
  expect(tidyEntries([null])).toEqual([]);
});
