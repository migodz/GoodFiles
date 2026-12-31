const HELD = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta"]);

/** Does nothing on its own, and can be held down while the mouse is used. */
export const isHeld = (key: string): boolean => HELD.has(key);

/** The last thing that was done in this window: with a key or not, and where the pointer is. */
export const lastInput = { byKey: false, x: Number.NaN, y: Number.NaN };

if (typeof window !== "undefined") {
  const options = { capture: true, passive: true };
  addEventListener(
    "keydown",
    ({ key }) => {
      if (!isHeld(key)) lastInput.byKey = true;
    },
    options,
  );
  for (const type of ["pointerdown", "wheel"]) {
    addEventListener(
      type,
      () => {
        lastInput.byKey = false;
      },
      options,
    );
  }
  for (const type of ["pointerdown", "pointermove"] as const) {
    addEventListener(
      type,
      ({ clientX, clientY }) => {
        lastInput.x = clientX;
        lastInput.y = clientY;
      },
      options,
    );
  }
}

/** So far the hand can move without meaning it, as in Windows. */
const TREMOR = 4;

/** Whether the pointer has really been moved away from where it was. */
export const hasMoved = (from: { x: number; y: number }, to: { x: number; y: number }): boolean =>
  !(Math.abs(to.x - from.x) <= TREMOR && Math.abs(to.y - from.y) <= TREMOR);
