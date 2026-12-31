import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

export default [
  {
    name: "onboarding-appearance",
    query: { ...folder, onboarding: "1" },
    shows: { role: "radiogroup", message: "onboarding.appearanceTitle" },
  },
  {
    name: "onboarding-locations",
    query: { ...folder, onboarding: "2" },
    shows: { role: "switch", message: "onboarding.importQuickAccessTitle" },
  },
  {
    name: "onboarding-many-locations",
    query: { ...folder, onboarding: "2", state: "many-locations" },
    shows: { role: "switch", message: "onboarding.importQuickAccessTitle" },
  },
  {
    name: "onboarding-ai",
    query: { ...folder, onboarding: "3" },
    shows: { role: "radiogroup", message: "onboarding.aiTitle" },
  },
  {
    name: "onboarding-host-missing",
    query: { ...folder, onboarding: "3", state: "host-missing" },
    shows: { role: "radiogroup", message: "error.unavailable" },
  },
] satisfies ScreenState[];
