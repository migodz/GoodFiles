import { Keyboard } from "@phosphor-icons/react";
import { CUSTOM, SCHEME } from "../../core/commands";
import { defineFeature } from "../../core/feature";
import { showError } from "../../core/notice";
import { startParams } from "../../core/params";
import { SheetHost } from "./sheet-host";
import { openSheet, SECTION } from "./store";

export default defineFeature({
  id: "shortcuts",
  settings: { [CUSTOM]: {}, [SCHEME]: "default" },
  commands: [
    {
      id: "shortcuts.open",
      icon: Keyboard,
      shortcuts: ["Ctrl+/"],
      group: "search",
      run: openSheet,
    },
  ],
  settingsSections: [
    {
      id: SECTION,
      icon: Keyboard,
      order: 300,
      load: () => import("./page"),
      entries: [
        {
          id: "shortcuts.scheme",
          label: "shortcuts.scheme",
          choices: ["settings.shortcuts.schemeDefault", "settings.shortcuts.schemeCustom"],
        },
        { id: "shortcuts.restore", label: "settings.shortcuts.restore" },
      ],
    },
  ],
  slots: { overlay: SheetHost },
  setup() {
    if (startParams.state === "shortcut-list") openSheet().catch(showError);
  },
});
