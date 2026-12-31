import { defineFeature } from "../../core/feature";
import { CommandBar } from "./command-bar";
import { setup } from "./store";

export default defineFeature({
  id: "command-bar",
  setup,
  // The bar handles them, see `command-bar.tsx`.
  keys: [
    { id: "command-bar.select", group: "palette", shortcuts: ["Up", "Down"] },
    { id: "command-bar.run", group: "palette", shortcuts: ["Enter"] },
    { id: "command-bar.location", group: "palette", shortcuts: ["Ctrl+Enter"] },
    { id: "command-bar.step", group: "palette", shortcuts: ["Tab", "Shift+Tab"] },
    { id: "command-bar.clear", group: "palette", shortcuts: ["Esc"] },
  ],
  slots: { overlay: CommandBar },
});
