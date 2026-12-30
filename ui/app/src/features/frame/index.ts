import { ArrowLeft, ArrowRight, Plus, SidebarSimple, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, navigate, useNavigation } from "../../core/navigation";
import { setSetting, useSettings } from "../../core/settings";
import { closeFloating, useFloating } from "./floating-sidebar";
import { loadLocations } from "./locations";
import { isFloating } from "./use-layout-steps";

export default defineFeature({
  id: "frame",
  settings: { "frame.sidebarOpen": true },
  setup() {
    loadLocations();
    useNavigation.subscribe(closeFloating);
  },
  commands: [
    {
      id: "frame.back",
      icon: ArrowLeft,
      shortcuts: ["Alt+Left", "Backspace"],
      enabled: () => activeTab().at > 0,
      watch: [useNavigation],
      run: () => navigate.go(-1),
    },
    {
      id: "frame.forward",
      icon: ArrowRight,
      shortcuts: ["Alt+Right"],
      enabled: () => activeTab().at < activeTab().history.length - 1,
      watch: [useNavigation],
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
      id: "frame.nextTab",
      shortcuts: ["Ctrl+Tab"],
      run: () => navigate.step(1),
    },
    {
      id: "frame.previousTab",
      shortcuts: ["Ctrl+Shift+Tab"],
      run: () => navigate.step(-1),
    },
    {
      id: "frame.toggleSidebar",
      icon: SidebarSimple,
      shortcuts: ["Ctrl+B"],
      run: async () => {
        if (isFloating()) {
          useFloating.setState(({ open }) => ({ open: !open }));
          return;
        }
        const open = useSettings.getState()["frame.sidebarOpen"];
        await setSetting("frame.sidebarOpen", !open);
      },
    },
  ],
});
