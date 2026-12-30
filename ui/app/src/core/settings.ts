import { create } from "zustand";
import { call, on } from "./bridge";
import { features } from "./feature";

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

/** Shows the new value at once and stores it. */
export function setSetting(key: string, value: unknown): Promise<unknown> {
  useSettings.setState({ [key]: value });
  return call("settings.set", { values: { [key]: value } });
}
