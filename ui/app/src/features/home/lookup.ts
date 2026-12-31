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
}

interface Lookup<T> {
  /** By path. */
  answers: StoreApi<Readonly<Record<string, T>>>;
  /** Asks for it soon. Returns what to do when it is no longer needed. */
  want: (path: string) => () => void;
  /** Everything is asked for again when it is next shown. Until then the old answers stay. */
  renew: () => void;
}

export function createLookup<T>({ ask, group, failed }: Options<T>): Lookup<T> {
  const store = createStore<Readonly<Record<string, T>>>(() => ({}));
  /** How many on screen wait for a path. */
  const waiting = new Map<string, number>();
  let asked = new Set<string>();
  let leave = new AbortController();
  let planned = false;
  let last = Number.NEGATIVE_INFINITY;

  const send = async (paths: readonly string[], round: Set<string>) => {
    let answers: readonly T[] = [];
    try {
      answers = await ask(paths, leave.signal);
    } catch (error) {
      if (failed) answers = paths.map(() => failed(error));
    }
    if (round !== asked) return;
    const found = paths.flatMap((path, index) => {
      const answer = answers[index];
      return answer === undefined ? [] : [[path, answer] as const];
    });
    if (found.length > 0) store.setState(Object.fromEntries(found));
  };
  const flush = () => {
    planned = false;
    last = performance.now();
    const groups = Map.groupBy(waiting.keys(), group);
    for (const path of waiting.keys()) asked.add(path);
    waiting.clear();
    for (const paths of groups.values()) {
      for (let at = 0; at < paths.length; at += MOST_AT_ONCE) {
        void send(paths.slice(at, at + MOST_AT_ONCE), asked);
      }
    }
  };
  const want = (path: string) => {
    if (asked.has(path)) return () => undefined;
    waiting.set(path, (waiting.get(path) ?? 0) + 1);
    if (!planned) setTimeout(flush, Math.max(0, last + PAUSE_MS - performance.now()));
    planned = true;
    return () => {
      const others = (waiting.get(path) ?? 1) - 1;
      if (others > 0) waiting.set(path, others);
      else waiting.delete(path);
    };
  };
  return {
    answers: store,
    want,
    renew() {
      asked = new Set();
      leave.abort();
      leave = new AbortController();
      if (Object.keys(store.getState()).length > KEPT) store.setState({}, true);
    },
  };
}

/** The answer as far as it is known. Asks for it while the component is on screen. */
export function useAnswer<T>({ answers, want }: Lookup<T>, path: string | null): T | undefined {
  useLayoutEffect(() => (path === null ? undefined : want(path)), [path, want]);
  return useStore(answers, (known) => (path === null ? undefined : known[path]));
}
