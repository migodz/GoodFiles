import { defineFeature } from "../../core/feature";
import { CommandBar } from "./command-bar";
import { setup } from "./store";

export default defineFeature({
  id: "command-bar",
  setup,
  slots: { overlay: CommandBar },
});
