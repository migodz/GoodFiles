import { defineFeature } from "../../core/feature";
import { Cover } from "./cover";
import { startFirstUse } from "./first-use";

export default defineFeature({
  id: "onboarding",
  slots: { overlay: Cover },
  setup: () => void startFirstUse(),
});
