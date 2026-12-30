import "@fontsource-variable/inter/index.css";
import "@fontsource-variable/noto-sans-sc/index.css";
import "@goodfiles/kit/base.css";
import { createRoot } from "react-dom/client";
import { App } from "./core/app";
import { call, connect } from "./core/bridge";
import { listenForShortcuts } from "./core/commands";
import { loadEnvironment } from "./core/environment";
import { type Feature, features, installFeatures } from "./core/feature";
import { hostTransport, inHost } from "./core/host";
import { readAhead } from "./core/later";
import { navigate } from "./core/navigation";
import { startParams } from "./core/params";
import { mark, markDrawn } from "./core/perf";
import { loadSettings } from "./core/settings";
import { Frame } from "./features/frame/frame";

const found = import.meta.glob<{ default: Feature }>("./features/*/index.ts", { eager: true });
installFeatures(Object.values(found).map((module) => module.default));

mark("ui:script");
if (__MOCK__ && !inHost) connect(await (await import("./core/mock")).mockTransport());
else connect(hostTransport);

await Promise.all([loadEnvironment(), loadSettings()]);
for (const feature of features()) feature.setup?.();
listenForShortcuts();

if (startParams.place) navigate.replace(startParams.place);

const root = document.getElementById("root");
if (root && __MOCK__ && startParams.sheet) {
  const { loadSheet } = await import("./core/sheet");
  const Sheet = await loadSheet(startParams.sheet);
  createRoot(root).render(<Sheet />);
} else if (root) createRoot(root).render(<App frame={Frame} />);
markDrawn("ui:first-drawing", 0);
await call("app.windowAction", { action: "ready" });
readAhead();
