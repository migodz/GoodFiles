// Questions that have to be answered before something is done, one at a time.
import { Fragment, type ReactNode } from "react";
import { create } from "zustand";
import { hasGoneOn, type Moment } from "./attention";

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
const waiting: { draw: Draw; since: Moment; resolve: (yes: boolean | null) => void }[] = [];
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
  const { draw, since, resolve } = next;
  if (hasGoneOn(since)) {
    resolve(null);
    askNext();
    return;
  }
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

/**
 * `since` is when the command began. Whoever has gone on to something else since then is not
 * asked, because the next key would be the answer: the caller gets `null`, and tells it in
 * another way. `false` when the question is closed without an answer. One waits for another.
 */
export function ask(draw: Draw, since: Moment): Promise<boolean | null> {
  // Now, so that it can be told at once, and again when its turn comes.
  if (hasGoneOn(since)) return Promise.resolve(null);
  return new Promise((resolve) => {
    waiting.push({ draw, since, resolve });
    askNext();
  });
}

export function Asked() {
  const { draw, asking, count } = useAsked();
  return <Fragment key={count}>{draw?.(asking)}</Fragment>;
}
