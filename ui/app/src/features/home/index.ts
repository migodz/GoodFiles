import { ArrowClockwise, House } from "@phosphor-icons/react";
import { call } from "../../core/bridge";
import { defineFeature } from "../../core/feature";
import { activeTab, navigate, placeOf, useNavigation } from "../../core/navigation";
import { startParams } from "../../core/params";
import { breadcrumbsOf } from "../folder/path";
import { useFolder } from "../folder/store";
import { lazyPart } from "./lazy-part";

const page = lazyPart(async () => (await import("./page")).HomePage);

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
  pages: { home: page.Part },
  commands: [
    {
      id: "home.open",
      icon: House,
      shortcuts: ["Alt+Home"],
      run: () => navigate.to({ kind: "home" }),
    },
    {
      id: "home.refresh",
      icon: ArrowClockwise,
      shortcuts: ["F5"],
      watch: [useNavigation],
      enabled: () => placeOf(activeTab()).kind === "home",
      run: async () => (await import("./store")).refreshHome(),
    },
  ],
  setup() {
    recordFolders();
    const read = () => void page.load().catch(() => undefined);
    const start = startParams.place ?? placeOf(activeTab());
    if (start.kind !== "home") requestIdleCallback(read, { timeout: 2000 });
    else {
      read();
      // The page and what it shows arrive together. If this fails, the page tries again.
      import("./store").then(({ startHome }) => startHome()).catch(() => undefined);
    }
  },
});
