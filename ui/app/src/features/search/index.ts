import { FileMagnifyingGlass, MagnifyingGlass } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { openCommandBar, useCommandBar } from "../command-bar/store";
import { useFloating } from "../frame/floating-sidebar";
import { followTags } from "./tags";

const currentFolder = (): string | null => {
  const place = placeOf(activeTab());
  return place.kind === "folder" ? place.path : null;
};

export default defineFeature({
  id: "search",
  // Before the bar is opened, so that nothing moves in it then.
  setup: () => requestIdleCallback(followTags, { timeout: 2000 }),
  commands: [
    {
      id: "search.open",
      icon: MagnifyingGlass,
      shortcuts: ["Ctrl+K", "Ctrl+F", "Ctrl+E", "F3"],
      // Pressed again, it marks the text, ready to be replaced. The floating sidebar gives way.
      overDialog: () => useCommandBar.getState().open || useFloating.getState().open,
      run: () => openCommandBar(),
    },
    {
      id: "search.contents",
      icon: FileMagnifyingGlass,
      shortcuts: ["Ctrl+Shift+F"],
      overDialog: () => useCommandBar.getState().open || useFloating.getState().open,
      run: () => openCommandBar({ contents: true }),
    },
    {
      id: "search.here",
      icon: MagnifyingGlass,
      enabled: () => currentFolder() !== null,
      watch: [useNavigation],
      run: () => openCommandBar({ within: currentFolder() }),
    },
  ],
});
