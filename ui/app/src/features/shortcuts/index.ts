import { Keyboard } from "@phosphor-icons/react";
import { CUSTOM, SCHEME } from "../../core/commands";
import { defineFeature } from "../../core/feature";
import { readGlobalShortcut } from "../../core/global-shortcut";
import { showError } from "../../core/notice";
import { startParams } from "../../core/params";
import { SheetHost } from "./sheet-host";
import { closeSheet, openSheet, SECTION, useSheet } from "./store";

export default defineFeature({
  id: "shortcuts",
  settings: { [CUSTOM]: {}, [SCHEME]: "default" },
  commands: [
    {
      id: "shortcuts.open",
      icon: Keyboard,
      shortcuts: ["Ctrl+/"],
      group: "search",
      // The same keys close it.
      overDialog: () => useSheet.getState().open,
      run: () => (useSheet.getState().open ? closeSheet() : openSheet()),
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
    // Commands with the same shortcut are shown without it. This can wait for the first page.
    requestIdleCallback(() => void readGlobalShortcut());
    if (startParams.state === "shortcut-list") openSheet().catch(showError);
  },
});
