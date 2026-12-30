import { create } from "zustand";
import { call, on } from "./bridge";
import { features } from "./feature";
import { showError } from "./notice";

/** Default values of every feature, overlaid with what is stored. */
export const useSettings = create<Record<string, unknown>>(() => ({}));

export async function loadSettings(): Promise<void> {
  const defaults: Record<string, unknown> = Object.assign({}, ...features().map((f) => f.settings));
  useSettings.setState(defaults);
  on("settings.changed", ({ values, reset }) => {
    useSettings.setState(values);
    if (reset.length > 0) {
      useSettings.setState(Object.fromEntries(reset.map((key) => [key, defaults[key]])));
    }
  });
  const { values } = await call("settings.get");
  useSettings.setState(values);
}

/** Current value of a setting. The type comes from the default the feature declared. */
export function useSetting<T>(key: string): T {
  return useSettings((all) => all[key]) as T;
}

/** Shows the new value at once and stores it. If that fails, the stored value returns. */
export async function setSetting(key: string, value: unknown): Promise<void> {
  const before = useSettings.getState()[key];
  useSettings.setState({ [key]: value });
  try {
    await call("settings.set", { values: { [key]: value } });
  } catch (error) {
    if (useSettings.getState()[key] === value) useSettings.setState({ [key]: before });
    showError(error, "notice.settingNotSaved");
  }
}
