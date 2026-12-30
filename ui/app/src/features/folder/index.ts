import { ArrowClockwise } from "@phosphor-icons/react";
import { call } from "../../core/bridge";
import { defineFeature } from "../../core/feature";
import { FolderPage } from "./folder-page";
import { setup, useFolder } from "./store";

export default defineFeature({
  id: "folder",
  setup,
  pages: { folder: FolderPage },
  commands: [
    {
      id: "folder.refresh",
      icon: ArrowClockwise,
      shortcuts: ["F5"],
      enabled: () => useFolder.getState().opened !== null,
      run: async () => {
        const { opened } = useFolder.getState();
        if (opened) await call("browse.refresh", { listing: opened.listing });
      },
    },
  ],
});
