import type { AppInfo } from "@goodfiles/contracts";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { connect, type Transport } from "./bridge";
import { loadEnvironment, useEnvironment } from "./environment";
import { useSettings } from "./settings";

const root = { lang: "", dataset: {} as Record<string, string> };
const info = { version: "1.0.0", locale: "zh-CN", theme: "light" } as AppInfo;
let receive: Parameters<Transport["start"]>[0];
let asked: { id: number };
const changed = (change: Partial<AppInfo>) =>
  receive.message({ event: "app.environmentChanged", data: { info: { ...info, ...change } } });

beforeAll(() => {
  vi.stubGlobal("document", { documentElement: root });
  vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "" }));
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => {} }));
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => {
      asked = request;
    },
  });
});
afterAll(() => vi.unstubAllGlobals());

test("what changes during the start counts, and the last language wins", async () => {
  let ready = () => {};
  const settings = new Promise<void>((resolve) => {
    ready = resolve;
  });
  const loaded = loadEnvironment(settings);
  // Windows turns dark before the answer arrives, which still says light.
  changed({ theme: "dark" });
  receive.message({ id: asked.id, result: info });
  ready();
  await loaded;
  expect(root.dataset.theme).toBe("dark");
  expect(root.lang).toBe("zh-CN");
  // The messages of the first language arrive after the second was chosen.
  useSettings.setState({ "settings.language": "en" });
  useSettings.setState({ "settings.language": "zh-CN" });
  await vi.waitFor(() => expect(root.lang).toBe("zh-CN"));
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(root.lang).toBe("zh-CN");
  expect(useEnvironment.getState().translator.locale).toBe("zh-CN");
});
