import { useEffect } from "react";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { release, sharing, titlesOf } from "../shortcuts/scheme";
import type { Problem } from "./recording";
import { SettingRow } from "./rows";
import { useShortcutControl } from "./shortcut-control";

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
const { getState, setState } = useGlobalShortcut;

export async function readGlobalShortcut(): Promise<void> {
  try {
    setState({ ...(await call("shell.globalShortcut")), unavailable: false });
  } catch (error) {
    const code = error instanceof HostError ? error.info.code : "internal";
    setState({ unavailable: `error.${code}` });
  }
}

/** Until it is stored, the one before works. Says when another application has the new one. */
export async function setGlobalShortcut(shortcut: string | null): Promise<Problem | null> {
  setState({ refused: false });
  try {
    await call("shell.setGlobalShortcut", { shortcut });
  } catch (error) {
    if (error instanceof HostError && error.info.code === "alreadyExists") return "taken";
    showError(error, "notice.settingNotSaved");
    return null;
  }
  setState({ shortcut, active: true });
  await readGlobalShortcut();
  return null;
}

const USUAL = "Ctrl+Alt+F";

export const isGlobalUsual = ({ shortcut }: State): boolean =>
  shortcut === undefined || shortcut === USUAL;

export async function restoreGlobalShortcut(): Promise<void> {
  if (isGlobalUsual(getState())) return;
  if (await setGlobalShortcut(USUAL)) setState({ refused: true });
}

/** The shortcut that works in every application, for a row with this id and name. */
export function useGlobalControl(id: string, label: string) {
  const text = useText();
  const { shortcut, active, unavailable, refused } = useGlobalShortcut();
  useEffect(() => {
    void readGlobalShortcut();
    return () => setState({ refused: false });
  }, []);
  const { note, tone, control } = useShortcutControl({
    id,
    label,
    everywhere: true,
    shortcuts: shortcut === undefined ? undefined : shortcut === null ? [] : [shortcut],
    usual: [USUAL],
    trouble: refused ? "taken" : active || !shortcut ? null : "inactive",
    unavailable,
    conflictOf: ([next]) => {
      const others = next === undefined ? [] : sharing(next, null);
      return next && others.length > 0 ? { shortcut: next, name: titlesOf(others, text) } : null;
    },
    change: async ([next = null]) => {
      const problem = await setGlobalShortcut(next);
      // The commands lose theirs only to one that works.
      if (!problem && next && getState().shortcut === next) release(next, null);
      return problem;
    },
  });
  return { note, tone, control, disabled: Boolean(unavailable) };
}

/** A row of the settings with it. The host keeps the shortcut. */
export function GlobalShortcut({ name }: { name: string }) {
  const { t } = useText();
  const { control, ...row } = useGlobalControl(name, t(`${name}.title`));
  return (
    <SettingRow name={name} {...row}>
      {control}
    </SettingRow>
  );
}
