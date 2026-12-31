import { defineFeature } from "../../core/feature";
import { laterRun } from "../../core/later";
import { activeTab, placeOf } from "../../core/navigation";
import { watch } from "../operations/selected";
import { Overlay } from "./overlay";

const openProperties = laterRun(async () => (await import("./store")).openProperties);

const inFolder = () => placeOf(activeTab()).kind === "folder";

export default defineFeature({
  id: "properties",
  slots: { overlay: Overlay },
  icons: () => import("./icons").then((m) => m.icons),
  commands: [
    {
      id: "properties.open",
      within: "noText",
      shortcuts: ["Alt+Enter"],
      watch,
      enabled: inFolder,
      run: () => openProperties(),
    },
    {
      // Also for a folder that cannot be opened for lack of rights.
      id: "properties.showPermissions",
      watch,
      enabled: inFolder,
      run: () => openProperties("permissions"),
    },
  ],
});
