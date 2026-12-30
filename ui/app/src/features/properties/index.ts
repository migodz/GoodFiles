import { Info, ShieldCheck } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, placeOf } from "../../core/navigation";
import { watch } from "../operations/selected";
import { PropertiesDialog } from "./properties-dialog";
import { openProperties } from "./store";

const inFolder = () => placeOf(activeTab()).kind === "folder";

export default defineFeature({
  id: "properties",
  slots: { overlay: PropertiesDialog },
  commands: [
    {
      id: "properties.open",
      icon: Info,
      within: "noText",
      shortcuts: ["Alt+Enter"],
      watch,
      enabled: inFolder,
      run: () => openProperties(),
    },
    {
      // Also for a folder that cannot be opened for lack of rights.
      id: "properties.showPermissions",
      icon: ShieldCheck,
      watch,
      enabled: inFolder,
      run: () => openProperties("permissions"),
    },
  ],
});
