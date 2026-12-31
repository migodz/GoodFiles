import { Sparkle } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { DialogHost } from "./dialog-host";
import { settingsEntriesOfAi } from "./entries";

export default defineFeature({
  id: "ai",
  slots: { overlay: DialogHost },
  settings: {
    "ai.enabled": false,
    "ai.model": "local",
    "ai.readNames": "allow",
    "ai.readContents": "ask",
    "ai.readImages": "ask",
  },
  settingsSections: [
    {
      id: "settings.ai",
      icon: Sparkle,
      order: 200,
      load: () => import("./settings-page"),
      entries: settingsEntriesOfAi,
    },
  ],
});
