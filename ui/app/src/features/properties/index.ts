import { defineFeature } from "../../core/feature";
import { laterIcons, laterRun } from "../../core/later";
import { activeTab, placeOf } from "../../core/navigation";
import { watch } from "../operations/selected";
import { Overlay } from "./overlay";

const icon = laterIcons(() => import("./icons"));

const openProperties = laterRun(() => import("./store").then((m) => m.openProperties));

const inFolder = () => placeOf(activeTab()).kind === "folder";

export default defineFeature({
  id: "properties",
  slots: { overlay: Overlay },
  commands: [
    {
      id: "properties.open",
      icon: icon("Info"),
      within: "noText",
      shortcuts: ["Alt+Enter"],
      watch,
      enabled: inFolder,
      run: () => openProperties(),
    },
    {
      // Also for a folder that cannot be opened for lack of rights.
      id: "properties.showPermissions",
      icon: icon("ShieldCheck"),
      watch,
      enabled: inFolder,
      run: () => openProperties("permissions"),
    },
  ],
});
