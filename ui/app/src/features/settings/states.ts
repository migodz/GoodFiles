import type { ScreenState } from "../../core/feature";

const folder = { page: "folder", path: "D:\\工作\\秋季画册项目" };

const every = { ...folder, state: "every-setting" };

/** What the card at the top of the page says in each of them. */
const indexStates = [
  ["", "settings.index.status.upToDate"],
  ["building", "settings.index.status.building"],
  ["beginning", "settings.index.status.buildingUnknown"],
  ["rebuilding", "settings.index.status.rebuilding"],
  ["updating", "settings.index.status.updating"],
  ["paused", "settings.index.status.paused"],
  ["failed", "settings.index.status.failed"],
  ["offline", "settings.index.status.offline"],
  ["none", "settings.index.status.none"],
  ["nested", "settings.index.status.upToDate"],
  ["unavailable", "settings.index.status.unknown"],
] as const;

/** What the card with the version says in each of them. */
const updateStates = [
  ["", "settings.about.upToDate"],
  ["checking", "settings.about.checking"],
  ["available", "settings.about.available"],
  ["downloading", "settings.about.downloading"],
  ["ready", "settings.about.ready"],
  ["check-fails", "settings.about.checkFailed"],
  ["install-fails", "settings.about.installFailed"],
  ["managed", "settings.about.checkUpdates"],
] as const;

export default [
  {
    name: "settings-general",
    query: { ...every, settings: "settings.general" },
    shows: { role: "combobox", message: "settings.general.startup.title" },
  },
  {
    name: "settings-files",
    query: { ...every, settings: "settings.files" },
    shows: { role: "radiogroup", message: "settings.files.defaultView.title" },
  },
  {
    name: "settings-preview",
    query: { ...every, settings: "settings.preview" },
    shows: { role: "radiogroup", message: "settings.preview.space.title" },
  },
  {
    name: "settings-appearance",
    query: { ...every, settings: "settings.appearance" },
    shows: { role: "radiogroup", message: "settings.appearance.theme.title" },
  },
  ...indexStates.map(([state, message]) => ({
    name: `settings-index${state && `-${state}`}`,
    query: { ...folder, settings: "settings.index", state: state ? `index-${state}` : "" },
    shows: { message },
  })),
  {
    name: "settings-privacy",
    query: { ...folder, settings: "settings.privacy", state: "apps-connected" },
    shows: { message: "settings.privacy.status.title" },
  },
  {
    name: "settings-privacy-cloud",
    query: { ...folder, settings: "settings.privacy", state: "apps-cloud" },
    shows: { message: "settings.privacy.status.cloudTitle" },
  },
  {
    name: "settings-privacy-unknown",
    query: { ...folder, settings: "settings.privacy", state: "apps-unknown" },
    shows: { message: "settings.privacy.status.unknown" },
  },
  ...updateStates.map(([state, message]) => ({
    name: `settings-about${state && `-${state}`}`,
    query: { ...folder, settings: "settings.about", state: state ? `update-${state}` : "" },
    shows: { message },
  })),
] satisfies ScreenState[];
