// The shortcut that opens the search from every application. The host keeps it, and its keys
// never reach the page.
import { create } from "zustand";
import { call, HostError } from "./bridge";

interface State {
  /** `undefined` until it is read. */
  shortcut: string | null | undefined;
  /** False when another application has it. */
  active: boolean;
  /** Message that says why it could not be read. */
  unavailable: string | false;
  /** The usual one was asked for, but another application has it. */
  refused: boolean;
}

export const useGlobalShortcut = create<State>(() => ({
  shortcut: undefined,
  active: true,
  unavailable: false,
  refused: false,
}));
const { setState } = useGlobalShortcut;

export const GLOBAL_USUAL = "Ctrl+Alt+F";

/** Also while it is not known, because then it cannot be changed. */
export const isGlobalUsual = ({ shortcut }: State): boolean =>
  shortcut === undefined || shortcut === GLOBAL_USUAL;

export async function readGlobalShortcut(): Promise<void> {
  try {
    setState({ ...(await call("shell.globalShortcut")), unavailable: false });
  } catch (error) {
    const code = error instanceof HostError ? error.info.code : "internal";
    setState({ unavailable: `error.${code}` });
  }
}

/** Until it is stored, the one before works. False when another application has the new one. */
export async function setGlobalShortcut(shortcut: string | null): Promise<boolean> {
  setState({ refused: false });
  try {
    await call("shell.setGlobalShortcut", { shortcut });
  } catch (error) {
    if (error instanceof HostError && error.info.code === "alreadyExists") return false;
    throw error;
  }
  setState({ shortcut, active: true });
  await readGlobalShortcut();
  return true;
}
