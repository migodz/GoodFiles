// What Windows keeps, not the settings: it can also change outside the application.
import type { Integration } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { showError } from "../../core/notice";

type Key = keyof Integration;

interface State {
  /** The last answer of Windows. */
  integration: Integration | null;
  /** What is being changed, and shown already. */
  changing: Partial<Integration>;
  /** Message that says why it could not be read. */
  unavailable: string | false;
}

export const useIntegration = create<State>(() => ({
  integration: null,
  changing: {},
  unavailable: false,
}));
const { getState, setState } = useIntegration;

/**
 * One after the other: a change always sends all values, and has to know what became of the
 * change before.
 */
let last: Promise<unknown> = Promise.resolve();
function next<T>(work: () => Promise<T>): Promise<T> {
  const done = last.then(work);
  last = done.catch(() => undefined);
  return done;
}

async function read(): Promise<void> {
  try {
    setState({ integration: await call("shell.integration"), unavailable: false });
  } catch (error) {
    const code = error instanceof HostError ? error.info.code : "internal";
    setState({ unavailable: `error.${code}` });
  }
}

/** Asks Windows again whenever the page opens. */
export const readIntegration = (): Promise<void> => next(read);

const write = async (key: Key, on: boolean): Promise<void> => {
  const { integration } = getState();
  if (!integration) return;
  setState({ integration: await call("shell.setIntegration", { ...integration, [key]: on }) });
};

/**
 * Changes one value. `also` changes what belongs to it and tells whether it has worked. If not,
 * and it has said why, this is taken back as well.
 */
export function setIntegration(
  key: Key,
  on: boolean,
  also?: () => Promise<boolean>,
): Promise<void> {
  if (!getState().integration || key in getState().changing) return Promise.resolve();
  setState(({ changing }) => ({ changing: { ...changing, [key]: on } }));
  return next(async () => {
    const before = getState().integration?.[key] ?? !on;
    try {
      await write(key, on);
      if (also && !(await also())) await write(key, before);
    } catch (error) {
      showError(error, "notice.settingNotSaved");
      // Some of it can have been changed.
      await read();
    }
    setState(({ changing: { [key]: _, ...others } }) => ({ changing: others }));
  });
}
