import type { ScreenState } from "../../core/feature";

export default [
  { name: "frame-controls", query: { sheet: "controls" }, shows: { role: "main" } },
] satisfies ScreenState[];
