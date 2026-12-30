// What Windows keeps, not the settings: it can also change outside the application.
import type { Integration } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { showError } from "../../core/notice";

interface State {
  integration: Integration | null;
  changing: keyof Integration | null;
  /** Message that says why it could not be read. */
  unavailable: string | false;
}

export const useIntegration = create<State>(() => ({
  integration: null,
  changing: null,
  unavailable: false,
}));

/** Asks Windows again whenever the page opens. */
export async function readIntegration(): Promise<void> {
  try {
    useIntegration.setState({ integration: await call("shell.integration"), unavailable: false });
  } catch (error) {
    const code = error instanceof HostError ? error.info.code : "internal";
    useIntegration.setState({ unavailable: `error.${code}` });
  }
}

/** Returns whether it has worked. Otherwise the former value is back, and a notice says why. */
export async function setIntegration(key: keyof Integration, on: boolean): Promise<boolean> {
  const before = useIntegration.getState().integration;
  if (!before) return false;
  const wanted = { ...before, [key]: on };
  useIntegration.setState({ integration: wanted, changing: key });
  try {
    useIntegration.setState({ integration: await call("shell.setIntegration", wanted) });
    return true;
  } catch (error) {
    useIntegration.setState({ integration: before });
    showError(error, "notice.settingNotSaved");
    return false;
  } finally {
    useIntegration.setState({ changing: null });
  }
}
