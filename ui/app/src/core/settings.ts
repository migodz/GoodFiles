import { create } from "zustand";
import { call, on } from "./bridge";
import { features } from "./feature";
import { showError } from "./notice";

/** Default values of every feature, overlaid with what is stored. */
export const useSettings = create<Record<string, unknown>>(() => ({}));

let empty = false;
/** Whether nothing at all was stored when the application started, as the first time. */
export const nothingStored = (): boolean => empty;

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
  empty = Object.keys(values).length === 0;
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
export async function setSetting(key: string, value: unknown): Promise<boolean> {
  const stored = useSettings.getState()[key];
  const change = saving.get(key) ?? { stored, waiting: 0, newest: 0 };
  saving.set(key, change);
  change.newest += 1;
  change.waiting += 1;
  const own = change.newest;
  let stores = true;
  useSettings.setState({ [key]: value });
  try {
    await call("settings.set", { values: { [key]: value } });
    change.stored = value;
  } catch (error) {
    stores = false;
    // A newer change decides by itself what is on screen in the end.
    if (own === change.newest) showError(error, "notice.settingNotSaved");
  }
  change.waiting -= 1;
  if (change.waiting > 0) return stores;
  saving.delete(key);
  useSettings.setState({ [key]: change.stored });
  return stores;
}
