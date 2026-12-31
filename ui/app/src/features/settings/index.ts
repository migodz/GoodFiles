import {
  Eye,
  GearSix,
  Info,
  ListBullets,
  MagnifyingGlass,
  PaintBrush,
  ShieldCheck,
  SlidersHorizontal,
} from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { showError } from "../../core/notice";
import { startParams } from "../../core/params";
import {
  aboutEntries,
  appearanceEntries,
  filesEntries,
  generalEntries,
  indexEntries,
  previewEntries,
  privacyEntries,
} from "./entries";
import { openSettings, sections } from "./store";
import { WindowHost } from "./window-host";

export default defineFeature({
  id: "settings",
  settings: {
    "settings.theme": "system",
    "settings.language": "system",
    "settings.reduceMotion": "system",
    "settings.startWith": "lastTabs",
    "settings.runInBackground": true,
    "settings.openFoldersIn": "tab",
    "settings.verifyCopies": false,
    "settings.notifyTransfers": true,
    "settings.matchPinyin": true,
    "settings.matchAllReadings": true,
    "settings.fuzzySounds": ["z/zh", "c/ch", "s/sh", "en/eng", "in/ing"],
    "settings.searchContents": true,
    "settings.keepRecent": true,
    "settings.keepSearchHistory": true,
    "settings.historyDays": 30,
    "settings.protectedFolders": "ask",
    "settings.autoUpdate": true,
    "settings.updateChannel": "stable",
  },
  commands: [
    {
      id: "settings.open",
      icon: GearSix,
      shortcuts: ["Ctrl+,"],
      run: () => openSettings(),
    },
  ],
  settingsSections: [
    {
      id: "settings.general",
      icon: SlidersHorizontal,
      order: 100,
      load: () => import("./general"),
      entries: generalEntries,
    },
    {
      id: "settings.appearance",
      icon: PaintBrush,
      order: 110,
      load: () => import("./appearance"),
      entries: appearanceEntries,
    },
    {
      id: "settings.files",
      icon: ListBullets,
      order: 120,
      load: () => import("./files"),
      entries: filesEntries,
    },
    {
      id: "settings.index",
      icon: MagnifyingGlass,
      order: 130,
      load: () => import("./search-index"),
      entries: indexEntries,
    },
    {
      id: "settings.preview",
      icon: Eye,
      order: 140,
      load: () => import("./preview"),
      entries: previewEntries,
    },
    {
      id: "settings.privacy",
      icon: ShieldCheck,
      order: 310,
      load: () => import("./privacy"),
      entries: privacyEntries,
    },
    {
      id: "settings.about",
      icon: Info,
      order: 320,
      load: () => import("./about"),
      entries: aboutEntries,
    },
  ],
  slots: { overlay: WindowHost },
  setup() {
    const { settings } = startParams;
    if (sections().some(({ id }) => id === settings)) {
      openSettings(settings ?? undefined).catch(showError);
    }
  },
});
