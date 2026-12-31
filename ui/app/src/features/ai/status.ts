// The models as the host sees them. Which one is used, and what it may read, are settings.
import type { AiStatus } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";

interface State {
  status: AiStatus | null;
  /** Message that says why the status could not be read. */
  unavailable: string | false;
}

export const useAi = create<State>(() => ({ status: null, unavailable: false }));

let news = 0;
const receive = (status: AiStatus): void => {
  news += 1;
  useAi.setState({ status, unavailable: false });
};

// For as long as the application runs, once a page has needed it.
on("ai.statusChanged", receive);

export async function readAiStatus(): Promise<void> {
  const before = news;
  try {
    const status = await call("ai.status");
    // What has arrived in the meantime is newer.
    if (news === before) receive(status);
  } catch (error) {
    // What was known before is still the best answer.
    if (useAi.getState().status) return;
    const code = error instanceof HostError ? error.info.code : "internal";
    useAi.setState({ unavailable: `error.${code}` });
  }
}
