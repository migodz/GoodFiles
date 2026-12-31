import { PlugsConnected } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { settingsEntriesOfMcp } from "./entries";

export default defineFeature({
  id: "mcp",
  settings: { "mcp.enabled": false },
  settingsSections: [
    {
      id: "settings.mcp",
      icon: PlugsConnected,
      order: 210,
      load: () => import("./settings-page"),
      entries: settingsEntriesOfMcp,
    },
  ],
});
