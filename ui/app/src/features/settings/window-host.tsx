import { useSettingsWindow } from "./store";

/** Empty until the settings are opened for the first time. */
export function WindowHost() {
  const Window = useSettingsWindow((state) => state.Window);
  return Window && <Window />;
}
