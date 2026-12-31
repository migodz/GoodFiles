import type { Commands, Events } from "@goodfiles/contracts";
import { vi } from "vitest";

type Handlers = {
  [C in keyof Commands]?: (params: Commands[C]["params"]) => Commands[C]["result"];
};

/** How long the test host needs for one request. */
export const TAKES_MS = 20;

/**
 * A host for tests of a store, with fake timers. Like the real one, it takes requests in the
 * order in which they come and answers after a while. What a handler throws is a failure.
 * Import everything else after this, because every test begins with new stores.
 */
export async function testHost(handlers: Handlers) {
  vi.resetModules();
  const { connect } = await import("../../core/bridge");
  const sent: { method: string; params: unknown }[] = [];
  let takes = TAKES_MS;
  let receive: (message: unknown) => void = () => undefined;
  const emit = <E extends keyof Events>(event: E, data: Events[E]) => receive({ event, data });
  const all: Handlers = {
    "settings.get": () => ({ values: {} }),
    // It tells every window, also the one that asked, before it answers.
    "settings.set": ({ values }) => {
      emit("settings.changed", { values, reset: [] });
      return {};
    },
    "search.indexStatus": () => ({
      locations: [],
      excluded: [],
      pendingContents: 0,
      paused: false,
      diskBytes: 0,
    }),
    "library.favorites": () => ({ items: [] }),
    "library.frequent": () => ({ items: [], total: 0 }),
    "library.hiddenFolders": () => ({ paths: [] }),
    "library.recent": () => ({ items: [], total: 0 }),
    ...handlers,
  };
  connect({
    start: ({ message }) => {
      receive = message;
    },
    send({ id, method, params }) {
      sent.push({ method, params });
      const rest = takes - TAKES_MS / 2;
      setTimeout(() => {
        let answer: object;
        try {
          const handle = all[method as keyof Commands] as (params: unknown) => unknown;
          answer = { result: handle(params) };
        } catch {
          answer = { error: { code: "internal" } };
        }
        // What was asked for later cannot change this answer any more.
        const copy = structuredClone(answer);
        setTimeout(() => receive({ id, ...copy }), rest);
      }, TAKES_MS / 2);
    },
  });
  return {
    emit,
    /** From now on, answers need so long. */
    answersAfter: (ms: number) => {
      takes = ms;
    },
    /** Parameters of every request of this kind so far. */
    sent: <C extends keyof Commands>(method: C) =>
      sent
        .filter((each) => each.method === method)
        .map(({ params }) => params) as Commands[C]["params"][],
    /** Something about recent items or folders is different now. */
    changed: () =>
      emit("library.changed", {
        recent: true,
        tags: false,
        favorites: false,
        searches: false,
        paths: [],
        more: false,
      }),
  };
}
