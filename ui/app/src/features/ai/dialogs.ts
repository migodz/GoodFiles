// The dialogs of AI, which any page can open. They are read when they are needed first.
import type { ComponentType } from "react";
import { create } from "zustand";
import { HostError } from "../../core/bridge";
import type { QuestionText } from "./consent";
import { readAiStatus, useAi } from "./status";

export type Decision = "deny" | "always" | "once";

export interface Question extends QuestionText {
  id: number;
  /** It comes right after an answer to another one, which it must not be taken for. */
  again: boolean;
  answer: (decision: Decision) => void;
}

interface State {
  Consent: ComponentType | null;
  Cloud: ComponentType | null;
  /** The first one is shown. */
  questions: readonly Question[];
  /** Set while the setup of the cloud model is open. */
  setup: { close: (saved: boolean) => void } | null;
}

export const useDialogs = create<State>(() => ({
  Consent: null,
  Cloud: null,
  questions: [],
  setup: null,
}));
const { getState, setState } = useDialogs;

let last = 0;

/** `null` when `signal` ended the wait: then nobody has decided anything. */
export async function askConsent(
  question: QuestionText & { again: boolean },
  signal: AbortSignal,
): Promise<Decision | null> {
  if (!getState().Consent) {
    const { ConsentDialog } = await import("./consent-dialog");
    setState({ Consent: ConsentDialog });
  }
  if (signal.aborted) return null;
  last += 1;
  const id = last;
  return new Promise((resolve) => {
    const finish = (decision: Decision | null) => {
      signal.removeEventListener("abort", withdraw);
      setState(({ questions }) => ({ questions: questions.filter((each) => each.id !== id) }));
      resolve(decision);
    };
    const withdraw = () => finish(null);
    signal.addEventListener("abort", withdraw);
    setState(({ questions }) => ({
      questions: [...questions, { ...question, id, answer: finish }],
    }));
  });
}

let opened: Promise<boolean> | null = null;

/** Opens the setup of the cloud model, and tells whether something was saved. */
export function openCloudSetup(): Promise<boolean> {
  opened ??= (async () => {
    try {
      if (!useAi.getState().status) await readAiStatus();
      if (!useAi.getState().status) throw new HostError({ code: "unavailable" });
      if (!getState().Cloud) setState({ Cloud: (await import("./cloud-dialog")).CloudDialog });
      return await new Promise<boolean>((resolve) => {
        const close = (saved: boolean) => {
          setState({ setup: null });
          resolve(saved);
        };
        setState({ setup: { close } });
      });
    } finally {
      opened = null;
    }
  })();
  return opened;
}
