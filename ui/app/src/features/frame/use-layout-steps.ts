import tokens from "@goodfiles/tokens/tokens.json";
import { useSyncExternalStore } from "react";

const steps = tokens.layout.steps.toReversed();
const current = () => steps.find((step) => innerWidth >= step.min) ?? tokens.layout.steps[0];

function subscribe(changed: () => void) {
  addEventListener("resize", changed);
  return () => removeEventListener("resize", changed);
}

/** Whether the sidebar floats above the page instead of standing beside it. */
export const isFloating = (): boolean => current()?.floating ?? false;

/** Widths for the current window size, from the design's responsive rules. */
export function useLayoutSteps() {
  const step = useSyncExternalStore(subscribe, current);
  if (!step) throw new Error("The layout has no steps");
  return step;
}
