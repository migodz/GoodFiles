import { ArrowLeft, ArrowRight, Plus, SidebarSimple, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { navigate } from "../../core/navigation";
import { setSetting, useSettings } from "../../core/settings";

export default defineFeature({
  id: "frame",
  settings: { "frame.sidebarOpen": true },
  commands: [
    {
      id: "frame.back",
      icon: ArrowLeft,
      shortcuts: ["Alt+Left"],
      run: () => navigate.go(-1),
    },
    {
      id: "frame.forward",
      icon: ArrowRight,
      shortcuts: ["Alt+Right"],
      run: () => navigate.go(1),
    },
    {
      id: "frame.newTab",
      icon: Plus,
      shortcuts: ["Ctrl+T"],
      run: () => navigate.openTab(),
    },
    {
      id: "frame.closeTab",
      icon: X,
      shortcuts: ["Ctrl+W"],
      run: () => navigate.closeTab(),
    },
    {
      id: "frame.toggleSidebar",
      icon: SidebarSimple,
      shortcuts: ["Ctrl+B"],
      run: async () => {
        const open = useSettings.getState()["frame.sidebarOpen"];
        await setSetting("frame.sidebarOpen", !open);
      },
    },
  ],
});
