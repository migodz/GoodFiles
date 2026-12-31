// Answers about single paths that arrive after a page is on screen: pictures, whether a file
// still exists, what is in a folder.
import { useLayoutEffect } from "react";
import { useStore } from "zustand";
import { createStore, type StoreApi } from "zustand/vanilla";

/** Between two rounds of questions. What was only scrolled past is not asked for. */
const PAUSE_MS = 100;
const MOST_AT_ONCE = 60;
/** So many answers are kept when no page shows them any more. */
const KEPT = 500;

interface Options<T> {
  /**
   * Same order as `paths`. Rejected when nothing could be found out. After `left`, nobody
   * waits for it any more.
   */
  ask: (paths: readonly string[], left: AbortSignal) => Promise<readonly T[]>;
  /** Paths with the same group are asked for together, so one slow place delays only its own. */
  group: (path: string) => string;
  /** Stands for an answer that failed. Without it, there is none. */
  failed?: (error: unknown) => T;
  /** `ask` gives up after `left`. Otherwise the answer still comes, and serves the next page. */
  stops?: boolean;
}

interface Lookup<T> {
  /** By path. */
  answers: StoreApi<Readonly<Record<string, T>>>;
  /** Asks for it soon. Returns what to do when it is no longer needed. */
  want: (path: string) => () => void;
  /** Everything is asked for again when it is next shown. Until then the old answers stay. */
  renew: () => void;
  /** The same, and at once for what is on screen. */
  refresh: () => void;
}

export function createLookup<T>({ ask, group, failed, stops }: Options<T>): Lookup<T> {
  const store = createStore<Readonly<Record<string, T>>>(() => ({}));
  /** How many on screen need a path. */
  const needed = new Map<string, number>();
  /** Nobody has to ask for these until the next `renew`. */
  const asked = new Set<string>();
  /** The host has not answered these. */
  const pending = new Set<string>();
  let leave = new AbortController();
  let planned = false;
  let last = Number.NEGATIVE_INFINITY;

  const send = async (paths: readonly string[]) => {
    const { signal } = leave;
    for (const path of paths) {
      asked.add(path);
      pending.add(path);
    }
    let answers: readonly T[] = [];
    try {
      answers = await ask(paths, signal);
    } catch (error) {
      if (failed) answers = paths.map(() => failed(error));
    }
    // By now, another request may be on its way.
    if (stops && signal.aborted) return;
    for (const path of paths) {
      pending.delete(path);
      if (needed.has(path)) asked.add(path);
    }
    const found = paths.flatMap((path, index) => {
      const answer = answers[index];
      return answer === undefined ? [] : [[path, answer] as const];
    });
    if (found.length > 0) store.setState(Object.fromEntries(found));
  };
  const flush = () => {
    planned = false;
    last = performance.now();
    const paths = [...needed.keys()].filter((path) => !asked.has(path) && !pending.has(path));
    for (const same of Map.groupBy(paths, group).values()) {
      for (let at = 0; at < same.length; at += MOST_AT_ONCE) {
        void send(same.slice(at, at + MOST_AT_ONCE));
      }
    }
  };
  const plan = () => {
    if (!planned) setTimeout(flush, Math.max(0, last + PAUSE_MS - performance.now()));
    planned = true;
  };
  const want = (path: string) => {
    needed.set(path, (needed.get(path) ?? 0) + 1);
    if (!asked.has(path)) plan();
    return () => {
      const others = (needed.get(path) ?? 1) - 1;
      if (others > 0) needed.set(path, others);
      else needed.delete(path);
    };
  };
  const renew = () => {
    asked.clear();
    if (stops) pending.clear();
    leave.abort();
    leave = new AbortController();
    if (Object.keys(store.getState()).length > KEPT) store.setState({}, true);
  };
  return {
    answers: store,
    want,
    renew,
    refresh() {
      renew();
      plan();
    },
  };
}

/** The answer as far as it is known. Asks for it while the component is on screen. */
export function useAnswer<T>({ answers, want }: Lookup<T>, path: string | null): T | undefined {
  useLayoutEffect(() => (path === null ? undefined : want(path)), [path, want]);
  return useStore(answers, (known) => (path === null ? undefined : known[path]));
}
