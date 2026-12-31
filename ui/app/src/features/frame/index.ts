import { ArrowLeft, ArrowRight, Plus, SidebarSimple, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { keepFocus, stepArea } from "../../core/focus";
import { followLocations } from "../../core/locations";
import { activeTab, navigate, placeOf, useNavigation } from "../../core/navigation";
import { setSetting, useSettings } from "../../core/settings";
import { closeFloating, useFloating } from "./floating-sidebar";
import { leaveSidebar } from "./sidebar";
import { isFloating } from "./use-layout-steps";

export default defineFeature({
  id: "frame",
  settings: { "frame.sidebarOpen": true },
  // The strip of tabs handles them, see `title-bar.tsx`.
  keys: [
    {
      id: "frame.tabs",
      group: "windows",
      shortcuts: ["Left", "Right"],
      also: ["Shift+Left", "Shift+Right"],
    },
  ],
  setup() {
    followLocations();
    let place = placeOf(activeTab());
    useNavigation.subscribe(() => {
      const before = place;
      place = placeOf(activeTab());
      if (place !== before) closeFloating();
    });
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
      run: () => {
        navigate.closeTab();
        keepFocus();
      },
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
    { id: "frame.nextArea", shortcuts: ["F6"], run: () => stepArea(1) },
    { id: "frame.previousArea", shortcuts: ["Shift+F6"], run: () => stepArea(-1) },
    {
      id: "frame.toggleSidebar",
      icon: SidebarSimple,
      shortcuts: ["Ctrl+B"],
      overDialog: () => useFloating.getState().open,
      run: async () => {
        if (isFloating()) {
          useFloating.setState(({ open }) => ({ open: !open }));
          return;
        }
        const open = useSettings.getState()["frame.sidebarOpen"];
        if (open) leaveSidebar();
        await setSetting("frame.sidebarOpen", !open);
      },
    },
  ],
});
