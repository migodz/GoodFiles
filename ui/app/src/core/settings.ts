import { create } from "zustand";
import { call, on } from "./bridge";
import { features } from "./feature";
import { showError } from "./notice";

/** Default values of every feature, overlaid with what is stored. */
export const useSettings = create<Record<string, unknown>>(() => ({}));

/** Settings with changes that have not been answered: what is stored, as far as is known. */
const saving = new Map<string, { stored: unknown; waiting: number; newest: number }>();

/** Takes over what is stored now. A change that is still on its way stays on screen. */
function follow(values: Record<string, unknown>): void {
  const arrived = Object.entries(values).filter(([key, value]) => {
    const change = saving.get(key);
    if (change) change.stored = value;
    return !change;
  });
  useSettings.setState(Object.fromEntries(arrived));
}

export async function loadSettings(): Promise<void> {
  const defaults: Record<string, unknown> = Object.assign({}, ...features().map((f) => f.settings));
  useSettings.setState(defaults);
  on("settings.changed", ({ values, reset }) =>
    follow({ ...values, ...Object.fromEntries(reset.map((key) => [key, defaults[key]])) }),
  );
  const { values } = await call("settings.get");
  useSettings.setState(values);
}

/** Current value of a setting. The type comes from the default the feature declared. */
export function useSetting<T>(key: string): T {
  return useSettings((all) => all[key]) as T;
}

/**
 * Shows the new value at once and stores it. If that fails, the stored value returns, and so
 * does `false`.
 */
export const setSetting = (key: string, value: unknown): Promise<boolean> =>
  setSettings({ [key]: value });

/** The same for several that belong together: all of them are stored or none. */
export async function setSettings(
  values: Readonly<Record<string, unknown>>,
  failure = "notice.settingNotSaved",
): Promise<boolean> {
  const shown = useSettings.getState();
  const changes = Object.entries(values).map(([key, value]) => {
    const change = saving.get(key) ?? { stored: shown[key], waiting: 0, newest: 0 };
    saving.set(key, change);
    change.newest += 1;
    change.waiting += 1;
    return { key, value, change, own: change.newest };
  });
  let stores = true;
  useSettings.setState(values);
  try {
    await call("settings.set", { values });
    for (const { change, value } of changes) change.stored = value;
  } catch (error) {
    stores = false;
    // A newer change decides by itself what is on screen in the end.
    if (changes.some(({ change, own }) => own === change.newest)) showError(error, failure);
  }
  for (const { change } of changes) change.waiting -= 1;
  const answered = changes.filter(({ change }) => change.waiting === 0);
  for (const { key } of answered) saving.delete(key);
  useSettings.setState(Object.fromEntries(answered.map(({ key, change }) => [key, change.stored])));
  return stores;
}
