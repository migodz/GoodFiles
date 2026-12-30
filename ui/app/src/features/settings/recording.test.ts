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
