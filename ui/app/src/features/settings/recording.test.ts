import { expect, test } from "vitest";
import { pressedOf, problemOf } from "./recording";

const event = (key: string, code: string, held: Partial<KeyboardEvent> = {}) =>
  ({ key, code, ...held }) as KeyboardEvent;

test.each(["Ctrl+K", "Alt+P", "Ctrl+Alt+F", "Ctrl+Shift++", "Ctrl++", "F9", "Shift+F12", "Ctrl+1"])(
  "%s can be a shortcut",
  (shortcut) => expect(problemOf(shortcut)).toBeNull(),
);

test.each(["G", "Shift+G", "+", "Shift++", "Enter", "Space", "Shift+Tab", "Up"])(
  "%s is needed for typing and moving",
  (shortcut) => expect(problemOf(shortcut)).toBe("invalid"),
);

test.each(["Alt+Tab", "Alt+F4", "Ctrl+Alt+Delete", "Win+E", "Ctrl+Win+F"])(
  "%s belongs to Windows",
  (shortcut) => expect(problemOf(shortcut)).toBe("system"),
);

test.each(["Ctrl+Dead", "Ctrl+CapsLock", "Ctrl+AudioVolumeUp", "Ctrl+Unidentified", "F25"])(
  "%s is no key for a shortcut",
  (shortcut) => expect(problemOf(shortcut)).toBe("invalid"),
);

test("a shortcut for every application takes nothing that others need", () => {
  const global = (shortcut: string) => problemOf(shortcut, { everywhere: true });
  expect(["Ctrl+Alt+F", "Alt+Space", "Shift+F5", "Alt+F24"].map(global)).toEqual(
    Array(4).fill(null),
  );
  expect(["F5", "Shift+G", "Space"].map(global)).toEqual(Array(3).fill("invalid"));
  expect(["F12", "Ctrl+F12", "Alt+F4", "Ctrl+Alt+Shift+Tab"].map(global)).toEqual(
    Array(4).fill("system"),
  );
  expect(problemOf("Alt+Space")).toBe("system");
});

test("keys that are held alone are the beginning of a shortcut", () => {
  expect(pressedOf(event("Control", "ControlLeft", { ctrlKey: true }))).toEqual({
    shortcut: "Ctrl",
    complete: false,
  });
  const both = { ctrlKey: true, altKey: true, shiftKey: true };
  expect(pressedOf(event("Shift", "ShiftLeft", both)).shortcut).toBe("Ctrl+Alt+Shift");
  // The last one was let go.
  expect(pressedOf(event("Control", "ControlLeft"))).toEqual({ shortcut: "", complete: false });
  expect(pressedOf(event("f", "KeyF", { ctrlKey: true, altKey: true }))).toEqual({
    shortcut: "Ctrl+Alt+F",
    complete: true,
  });
});
