import { FileMagnifyingGlass, MagnifyingGlass } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { openCommandBar, useCommandBar } from "../command-bar/store";
import { useFloating } from "../frame/floating-sidebar";
import { followIndex, useRebuild } from "./index-status";
import { RebuildDialog } from "./rebuild-dialog";
import { followTags } from "./tags";

const currentFolder = (): string | null => {
  const place = placeOf(activeTab());
  return place.kind === "folder" ? place.path : null;
};

/** Also while the bar is open already; the floating sidebar gives way. */
const overDialog = () =>
  !useRebuild.getState().open && (useCommandBar.getState().open || useFloating.getState().open);

export default defineFeature({
  id: "search",
  // Before the bar is opened, so that nothing moves in it then.
  setup: () => {
    const follow = () => {
      followTags();
      followIndex();
    };
    requestIdleCallback(follow, { timeout: 2000 });
  },
  slots: { overlay: RebuildDialog },
  commands: [
    {
      id: "search.open",
      icon: MagnifyingGlass,
      shortcuts: ["Ctrl+K", "Ctrl+F", "Ctrl+E", "F3"],
      // Pressed again, it marks the text, ready to be replaced.
      overDialog,
      run: () => openCommandBar(),
    },
    {
      id: "search.contents",
      icon: FileMagnifyingGlass,
      shortcuts: ["Ctrl+Shift+F"],
      overDialog,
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
