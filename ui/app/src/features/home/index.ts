import { House } from "@phosphor-icons/react";
import { call } from "../../core/bridge";
import { defineFeature } from "../../core/feature";
import { activeTab, navigate, placeOf } from "../../core/navigation";
import { startParams } from "../../core/params";
import { breadcrumbsOf } from "../folder/path";
import { useFolder } from "../folder/store";
import { lazyPage } from "./lazy-page";

const page = lazyPage(async () => (await import("./page")).HomePage);

/** Only the interface knows which folders are entered. Drives always stand on the page anyway. */
function recordFolders(): void {
  useFolder.subscribe(({ opened }, before) => {
    if (!opened || opened === before.opened || breadcrumbsOf(opened.path).length < 2) return;
    const { path } = opened;
    // The folder itself is more urgent.
    requestIdleCallback(() =>
      call("library.recordOpened", { paths: [path] }).catch(() => undefined),
    );
  });
}

export default defineFeature({
  id: "home",
  pages: { home: page.Page },
  commands: [
    {
      id: "home.open",
      icon: House,
      shortcuts: ["Alt+Home"],
      run: () => navigate.to({ kind: "home" }),
    },
  ],
  setup() {
    recordFolders();
    const read = () => void page.load().catch(() => undefined);
    const start = startParams.place ?? placeOf(activeTab());
    if (start.kind === "home") read();
    else requestIdleCallback(read, { timeout: 2000 });
  },
});
