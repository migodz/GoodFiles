// Runs the interface without the host. Each feature keeps its sample answers in its own
// `mock.ts`; this file only collects them.
import type { AppInfo, Commands, Events } from "@goodfiles/contracts";
import { HostError, type Transport } from "./bridge";
import { startParams } from "./params";

export interface MockHost {
  emit<E extends keyof Events>(event: E, data: Events[E]): void;
  frame(bytes: ArrayBuffer): void;
}

export type MockHandlers = {
  [C in keyof Commands]?: (
    params: Commands[C]["params"],
    host: MockHost,
  ) => Commands[C]["result"] | Promise<Commands[C]["result"]>;
};

const dark = matchMedia("(prefers-color-scheme: dark)");

const appInfo = (): AppInfo => ({
  version: "0.0.0",
  locale: startParams.lang ?? navigator.language,
  theme: startParams.theme ?? (dark.matches ? "dark" : "light"),
  accessibility: {
    reduceMotion: matchMedia("(prefers-reduced-motion: reduce)").matches,
    highContrast: matchMedia("(forced-colors: active)").matches,
  },
});

const coreHandlers: MockHandlers = {
  "app.getInfo": appInfo,
  "app.windowAction": () => ({}),
  "app.recordPerf": () => ({}),
  "settings.get": () => ({ values: {} }),
  "settings.set": () => {
    if (startParams.state === "disk-full") throw new HostError({ code: "diskFull" });
    return {};
  },
};

export async function mockTransport(): Promise<Transport> {
  const files = import.meta.glob<{ default: MockHandlers }>("../features/*/mock.ts");
  const loaded = await Promise.all(Object.values(files).map((load) => load()));
  const handlers: MockHandlers = Object.assign({}, coreHandlers, ...loaded.map((m) => m.default));

  let receive: Parameters<Transport["start"]>[0] | null = null;
  const host: MockHost = {
    emit: (event, data) => queueMicrotask(() => receive?.message({ event, data })),
    frame: (bytes) => queueMicrotask(() => receive?.frame(bytes)),
  };
  return {
    start(target) {
      receive = target;
      dark.addEventListener("change", () =>
        host.emit("app.environmentChanged", { info: appInfo() }),
      );
    },
    async send({ id, method, params }) {
      const handler = handlers[method as keyof Commands] as
        | ((params: unknown, host: MockHost) => unknown)
        | undefined;
      try {
        if (!handler) throw new HostError({ code: "unavailable" });
        const result = await handler(params, host);
        receive?.message({ id, result });
      } catch (error) {
        const info = error instanceof HostError ? error.info : { code: "internal" as const };
        receive?.message({ id, error: info });
      }
    },
  };
}
