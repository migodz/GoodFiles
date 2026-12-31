import { PlugsConnected } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { settingsEntriesOfMcp } from "./entries";
import { RequestHost } from "./request-host";
import { followRequests } from "./requests";

export default defineFeature({
  id: "mcp",
  settings: { "mcp.enabled": false },
  slots: { overlay: RequestHost },
  setup: () => void followRequests(),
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
