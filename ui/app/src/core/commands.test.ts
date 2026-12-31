import { beforeEach, expect, test, vi } from "vitest";
import { HostError } from "./bridge";
import { assignedOf, needsKey, runCommand, shortcutOf, shortcutsOf } from "./commands";
import { installFeatures } from "./feature";
import { useGlobalShortcut } from "./global-shortcut";
import { useNotices } from "./notice";

const press = (key: string, code: string, held: Partial<KeyboardEvent> = { ctrlKey: true }) =>
  shortcutOf({ key, code, ...held } as KeyboardEvent);

beforeEach(() => useNotices.setState({ notices: [] }));

test("letters follow the keyboard layout", () => {
  // AZERTY: the key in the place of W types Z.
  expect(press("z", "KeyW")).toBe("Ctrl+Z");
  expect(press("w", "KeyZ")).toBe("Ctrl+W");
  expect(press("&", "Digit1")).toBe("Ctrl+1");
  expect(press("Z", "KeyZ", { ctrlKey: true, shiftKey: true })).toBe("Ctrl+Shift+Z");
});

test("shortcuts work while the keyboard types no Latin letters", () => {
  expect(press("Process", "KeyK")).toBe("Ctrl+K");
  expect(press("л", "KeyK")).toBe("Ctrl+K");
});

test("what has the keyboard keeps only the keys that it needs", () => {
  // Answers like an element of this kind.
  const at = (kind: "text" | "choice" | "button") => ({
    matches: (selector: string) =>
      selector.includes("checkbox")
        ? kind === "choice"
        : selector.startsWith("input")
          ? kind !== "button"
          : kind === "button",
  });
  expect(needsKey(at("text"), "Esc")).toBe(true);
  expect(needsKey(at("text"), "Ctrl+A")).toBe(true);
  expect(needsKey(at("text"), "Ctrl+K")).toBe(false);
  expect(needsKey(at("text"), "F6")).toBe(false);
  expect(needsKey(at("text"), "Shift+F6")).toBe(false);
  expect(needsKey(at("text"), "Shift+F")).toBe(true);
  expect(needsKey(at("choice"), "Space")).toBe(true);
  expect(needsKey(at("choice"), "Shift+Left")).toBe(true);
  expect(needsKey(at("choice"), "Esc")).toBe(false);
  expect(needsKey(at("choice"), "Ctrl+A")).toBe(false);
  expect(needsKey(at("button"), "Enter")).toBe(true);
  expect(needsKey(at("button"), "Down")).toBe(false);
  expect(needsKey(null, "Enter")).toBe(false);
});

test("a command that fails says why, and one that does not apply does nothing", async () => {
  const run = () => {
    throw new HostError({ code: "offline" });
  };
  installFeatures([
    {
      id: "test",
      commands: [
        { id: "test.off", enabled: () => false, watch: [], run },
        { id: "test.later", run: async () => run() },
        { id: "test.now", run },
      ],
    },
  ]);
  expect(runCommand("test.off")).toBe(false);
  expect(useNotices.getState().notices).toEqual([]);
  for (const id of ["test.later", "test.now"]) {
    useNotices.setState({ notices: [] });
    expect(runCommand(id)).toBe(true);
    await vi.waitFor(() => expect(useNotices.getState().notices).toHaveLength(1));
    expect(useNotices.getState().notices[0]).toMatchObject({
      kind: "error",
      text: "error.offline",
    });
  }
});

test("a shortcut that works everywhere reaches no command", () => {
  const command = { id: "test.now", shortcuts: ["Ctrl+/", "F8"], run: () => {} };
  useGlobalShortcut.setState({ shortcut: "Ctrl+/" });
  expect(shortcutsOf(command)).toEqual(["F8"]);
  expect(assignedOf(command)).toEqual(["Ctrl+/", "F8"]);
  useGlobalShortcut.setState({ shortcut: null });
  expect(shortcutsOf(command)).toEqual(["Ctrl+/", "F8"]);
});
