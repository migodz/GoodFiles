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

/** Resolves to `false` when the question is closed without an answer. */
export function ask(draw: Draw): Promise<boolean> {
  useAsked.getState().asking.answer(false);
  return new Promise((resolve) => {
    const answer = (yes: boolean) => {
      const { asking } = useAsked.getState();
      if (asking.answer !== answer || !asking.open) return;
      // The text stays while the dialog fades out.
      useAsked.setState({ asking: { open: false, answer } });
      resolve(yes);
    };
    useAsked.setState(({ count }) => ({ draw, asking: { open: true, answer }, count: count + 1 }));
  });
}

export function Asked() {
  const { draw, asking, count } = useAsked();
  return <Fragment key={count}>{draw?.(asking)}</Fragment>;
}
