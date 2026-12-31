// Short messages at the bottom of the window, for what has no better place on the page.
import type { MessageValues } from "@goodfiles/i18n";
import type { Icon } from "@phosphor-icons/react";
import { create } from "zustand";
import { HostError } from "./bridge";

export interface NoticeAction {
  /** Message key. */
  text: string;
  /** Shown beside it, for example `Ctrl+Z`. */
  shortcut?: string;
  /** The notice goes away first. */
  run: () => void | Promise<void>;
}

export interface Notice {
  /** One with the same id takes the place of the one on screen, for example while work goes on. */
  id?: string;
  /**
   * `success` stays for 6 seconds, `info` for 3. An `error` stays until it is closed, and
   * `progress` until another kind takes its place. A `request` of another application waits for
   * an answer: only who shows it takes it away, and there is one at a time.
   */
  kind: "success" | "info" | "error" | "progress" | "request";
  /** Message key. */
  text: string;
  values?: MessageValues;
  /** Message key of the reason, below the text. */
  detail?: string;
  detailValues?: MessageValues;
  /** For `info`: what was done. For `request`: what it is about. */
  icon?: Icon;
  /** From 0 to 1, or null while the amount is unknown. */
  progress?: number | null;
  action?: NoticeAction;
  /** A press on the notice leads to more about it. */
  onOpen?: () => void;
  /**
   * The same action several times in a row becomes one notice: while one with the same `to` is on
   * screen, their `count`s are added, and `many` is the message with the sum. The action is
   * that of the last one.
   */
  adds?: { to: string; many: string };
}

export interface ShownNotice extends Notice {
  id: string;
  /** Changes when it is replaced, and the time starts again. */
  version: number;
  /** When it appeared, in the time of `performance.now()`. */
  since: number;
  leaving?: boolean;
}

/** Oldest first. */
export const useNotices = create<{ notices: readonly ShownNotice[] }>(() => ({ notices: [] }));

/** On screen at the same time. */
export const MOST_NOTICES = 3;
let last = 0;

/** Returns the id, to change or close the notice later. */
export function notify(notice: Notice): string {
  last += 1;
  const { notices } = useNotices.getState();
  const same = notices.find(
    (each) =>
      each.id === notice.id ||
      (notice.adds &&
        !each.leaving &&
        each.adds?.to === notice.adds.to &&
        each.kind === notice.kind),
  );
  const id = same?.id ?? notice.id ?? `notice-${last}`;
  const shown: ShownNotice = {
    ...notice,
    id,
    version: last,
    since: same?.since ?? performance.now(),
  };
  if (same && notice.adds && same.id !== notice.id) {
    const count = Number(same.values?.count ?? 1) + Number(notice.values?.count ?? 1);
    shown.text = notice.adds.many;
    shown.values = { ...notice.values, count };
  }
  const next = same ? notices.map((each) => (each === same ? shown : each)) : [...notices, shown];
  useNotices.setState({ notices: next });
  const staying = next.filter((each) => !each.leaving && each !== shown);
  if (staying.length >= MOST_NOTICES) {
    const given =
      staying.find((each) => each.kind === notice.kind) ??
      staying.find((each) => each.kind === "success" || each.kind === "info") ??
      staying.find((each) => each.kind !== "request");
    if (given) closeNotice(given.id);
  }
  return id;
}

/** All of them without an id, except for a request. They fade out first. */
export function closeNotice(id?: string): void {
  useNotices.setState(({ notices }) => ({
    notices: notices.map((each) =>
      (id === undefined ? each.kind !== "request" : each.id === id)
        ? { ...each, leaving: true }
        : each,
    ),
  }));
}

/** Once it has faded out, unless it is back by now. */
export function dropNotice(id: string): void {
  useNotices.setState(({ notices }) => ({
    notices: notices.filter((each) => each.id !== id || !each.leaving),
  }));
}

/** Says why something failed, after `text` when the reason alone does not tell what. */
export function showError(error: unknown, text?: string, values?: MessageValues): void {
  const code = error instanceof HostError ? error.info.code : "internal";
  if (code === "cancelled") return;
  const reason = `error.${code}`;
  notify({
    // The same failure again is not a second one to close.
    id: `error-${text ?? code}`,
    kind: "error",
    text: text ?? reason,
    ...(values && { values }),
    ...(text && { detail: reason }),
  });
}
