import { MagnifyingGlass } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { openCommandBar, useCommandBar } from "../command-bar/store";
import { useFloating } from "../frame/floating-sidebar";

export default defineFeature({
  id: "search",
  commands: [
    {
      id: "search.open",
      icon: MagnifyingGlass,
      shortcuts: ["Ctrl+K", "Ctrl+F", "Ctrl+E", "F3"],
      // Pressed again, it marks the text, ready to be replaced. The floating sidebar gives way.
      overDialog: () => useCommandBar.getState().open || useFloating.getState().open,
      run: () => openCommandBar(),
    },
  ],
});
