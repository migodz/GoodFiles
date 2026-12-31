import { GearSix, PaintBrush } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { showError } from "../../core/notice";
import { startParams } from "../../core/params";
import { appearanceEntries } from "./entries";
import { openSettings, sections } from "./store";
import { WindowHost } from "./window-host";

export default defineFeature({
  id: "settings",
  settings: {
    "settings.theme": "system",
    "settings.language": "system",
    "settings.reduceMotion": "system",
  },
  commands: [
    {
      id: "settings.open",
      icon: GearSix,
      shortcuts: ["Ctrl+,"],
      run: () => openSettings(),
    },
  ],
  settingsSections: [
    {
      id: "settings.appearance",
      icon: PaintBrush,
      order: 110,
      load: () => import("./appearance"),
      entries: appearanceEntries,
    },
  ],
  slots: { overlay: WindowHost },
  setup() {
    const { settings } = startParams;
    if (sections().some(({ id }) => id === settings)) {
      openSettings(settings ?? undefined).catch(showError);
    }
  },
});
