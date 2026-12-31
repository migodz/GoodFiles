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
  /**
   * One with the same id takes the place of the one on screen, for example while work goes on.
   * Every piece of work has its own.
   */
  id?: string;
  /**
   * `success` stays for 6 seconds, `info` for 3. An `error` stays until it is closed, and
   * `progress` until another kind takes its place. Work whose notice the user has closed is
   * not shown again before it ends.
   */
  kind: "success" | "info" | "error" | "progress";
  /** Message key. */
  text: string;
  values?: MessageValues;
  /** Message key of the reason, below the text. */
  detail?: string;
  detailValues?: MessageValues;
  /** For `info`: what was done. */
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
  leaving?: boolean;
  /** An error, or work that goes on, without room for now. It returns when there is some. */
  waiting?: boolean;
}

/** Oldest first. */
export const useNotices = create<{ notices: readonly ShownNotice[] }>(() => ({ notices: [] }));

const MOST = 3;
let last = 0;
/** Work whose notice the user has closed. It only says how it ended. */
const silent = new Set<string>();

/** Returns the id, to change or close the notice later. */
export function notify(notice: Notice): string {
  last += 1;
  const { notices } = useNotices.getState();
  const id = notice.id ?? `notice-${last}`;
  if (notice.kind !== "progress") silent.delete(id);
  else if (silent.has(id)) return id;
  const same = notices.find((each) => each.id === id);
  const like = notices.find(
    (each) =>
      each !== same &&
      !each.leaving &&
      notice.adds !== undefined &&
      each.adds?.to === notice.adds.to &&
      each.kind === notice.kind,
  );
  if (like && notice.adds) {
    const count = Number(like.values?.count ?? 1) + Number(notice.values?.count ?? 1);
    const { many: text } = notice.adds;
    const sum = {
      ...notice,
      id: like.id,
      version: last,
      text,
      values: { ...notice.values, count },
    };
    // The work that this ends has no notice of its own any more.
    const others = notices.map((each) => (each === same ? leave(each) : each));
    const next = like.waiting
      ? [...others.filter((each) => each !== like), sum]
      : others.map((each) => (each === like ? sum : each));
    useNotices.setState({ notices: arrange(next, sum) });
    return like.id;
  }
  const shown: ShownNotice = { ...notice, id, version: last };
  if (same?.waiting && notice.kind === "progress") shown.waiting = true;
  const next =
    same && (!same.waiting || shown.waiting)
      ? notices.map((each) => (each === same ? shown : each))
      : [...notices.filter((each) => each !== same), shown];
  useNotices.setState({ notices: arrange(next, shown) });
  return id;
}

const leave = (notice: ShownNotice): ShownNotice => ({ ...notice, leaving: true });

/**
 * Which of too many gives way to the newest. What was done is told in any case, because it may
 * have to be undone. Work that goes on takes the place of nothing.
 */
function givesWay(shown: readonly ShownNotice[], newest: ShownNotice): ShownNotice {
  const oldest = (...kinds: Notice["kind"][]) =>
    shown.find((each) => each !== newest && kinds.includes(each.kind));
  if (newest.kind === "progress") return newest;
  return (
    (newest.kind === "error" ? undefined : oldest(newest.kind)) ??
    oldest("success", "info") ??
    oldest("progress") ??
    oldest("error") ??
    newest
  );
}

const isLasting = ({ kind }: Notice) => kind === "error" || kind === "progress";

/** Makes room for the newest, or uses the room that another one has left. */
function arrange(notices: readonly ShownNotice[], newest?: ShownNotice): readonly ShownNotice[] {
  const shown = notices.filter((each) => !each.leaving && !each.waiting);
  if (newest && shown.length > MOST) {
    const given = givesWay(shown, newest);
    const gone = isLasting(given) ? { ...given, waiting: true } : leave(given);
    return notices.map((each) => (each === given ? gone : each));
  }
  if (shown.length >= MOST) return notices;
  const back =
    notices.findLast((each) => each.waiting && each.kind === "error") ??
    notices.find((each) => each.waiting);
  if (!back) return notices;
  return arrange(notices.map((each) => (each === back ? { ...back, waiting: false } : each)));
}

/** All of them without an id. They fade out first. Returns whether there was one to close. */
export function closeNotice(id?: string): boolean {
  if (id !== undefined) silent.delete(id);
  const { notices } = useNotices.getState();
  const closed = notices.filter((each) => !each.leaving && (id === undefined || each.id === id));
  if (closed.length === 0) return false;
  const next = notices
    .filter((each) => !(each.waiting && closed.includes(each)))
    .map((each) => (closed.includes(each) ? leave(each) : each));
  useNotices.setState({ notices: arrange(next) });
  return true;
}

/** The user has closed it. */
export function dismissNotice(id: string): boolean {
  const { notices } = useNotices.getState();
  const isWork = notices.some((each) => each.id === id && each.kind === "progress");
  if (!closeNotice(id)) return false;
  if (isWork) silent.add(id);
  return true;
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
    // The same failure again is not a second one to close. That of another file is.
    id: `error-${JSON.stringify([text ?? code, values])}`,
    kind: "error",
    text: text ?? reason,
    ...(values && { values }),
    ...(text && { detail: reason }),
  });
}
