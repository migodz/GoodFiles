// Questions that have to be answered before something is done, one at a time.
import { Fragment, type ReactNode } from "react";
import { create } from "zustand";

export interface Asking {
  open: boolean;
  answer: (yes: boolean) => void;
}

type Draw = (asking: Asking) => ReactNode;

export const useAsked = create<{ draw: Draw | null; asking: Asking; count: number }>(() => ({
  count: 0,
  draw: null,
  asking: { open: false, answer: () => undefined },
}));

/** Not shown yet, the one that waits longest first. */
const waiting: { draw: Draw; resolve: (yes: boolean) => void }[] = [];
/** Dialogs with their own questions, such as those about names that are taken. */
const others = new Set<() => boolean>();
/** The text stays so long while the dialog fades out. */
const FADE_MS = 400;

export const waitForDialog = (isOpen: () => boolean): void => {
  others.add(isOpen);
};

/** To be called as well when one of the other dialogs has closed. */
export function askNext(): void {
  const { asking, count } = useAsked.getState();
  if (asking.open || [...others].some((isOpen) => isOpen())) return;
  const next = waiting.shift();
  if (!next) return;
  const { draw, resolve } = next;
  const answer = (yes: boolean) => {
    const now = useAsked.getState().asking;
    if (now.answer !== answer || !now.open) return;
    useAsked.setState({ asking: { open: false, answer } });
    resolve(yes);
    // After what follows the answer, which can be another question.
    setTimeout(askNext);
    // It may hold a password.
    setTimeout(() => {
      if (useAsked.getState().asking.answer === answer) useAsked.setState({ draw: null });
    }, FADE_MS);
  };
  useAsked.setState({ draw, asking: { open: true, answer }, count: count + 1 });
}

/** Resolves to `false` when the question is closed without an answer. One waits for another. */
export function ask(draw: Draw): Promise<boolean> {
  return new Promise((resolve) => {
    waiting.push({ draw, resolve });
    askNext();
  });
}

export function Asked() {
  const { draw, asking, count } = useAsked();
  return <Fragment key={count}>{draw?.(asking)}</Fragment>;
}
