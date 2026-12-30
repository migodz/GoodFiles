// Tells about longer operations of this window: how far they are, and in the background, when
// they have ended.
import type { OperationStatus, TaskId } from "@goodfiles/contracts";
import { call, on } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { activeTab, navigate, placeOf, useNavigation } from "../../core/navigation";
import { closeNotice, notify, useNotices } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { isEnded, percentOf } from "./progress";
import { transferText, workingText } from "./results";
import { type Task, useTasks } from "./tasks";

/** An operation that takes less is over before a notice about it could be read. */
const LONG_MS = 2000;
/** The first estimates are often far off. */
const TRUSTED_AFTER_MS = 500;

const PREFIX = "transfer-";
/** All notices about one operation take the same place. */
export const noticeId = (task: TaskId): string => `${PREFIX}${task}`;

/** An operation of this window. */
interface Followed {
  sinceMs: number;
  /** It can go on again when what failed is tried once more. */
  isOver: boolean;
  /** Percent on screen, `null` while unknown; `undefined` when there is no notice. */
  shown?: number | null | undefined;
  /** Closed by the reader. */
  isClosed?: boolean;
}

const followed = new Map<TaskId, Followed>();

const isShown = (task: TaskId): boolean =>
  useNotices.getState().notices.some(({ id, leaving }) => id === noticeId(task) && !leaving);

function hide(task: TaskId, state: Followed): void {
  if (state.shown === undefined) return;
  state.shown = undefined;
  closeNotice(noticeId(task));
}

const isLong = ({ progress }: Task, { sinceMs }: Followed): boolean => {
  const elapsed = performance.now() - sinceMs;
  const left = elapsed < TRUSTED_AFTER_MS ? 0 : (progress.remaining?.ms ?? 0);
  return elapsed + left >= LONG_MS;
};

const WORKING: ReadonlySet<OperationStatus["state"]> = new Set([
  "preparing",
  "running",
  "verifying",
]);

function show(task: TaskId, now: Task, state: Followed): void {
  if (state.shown !== undefined && !isShown(task)) {
    state.isClosed = true;
    state.shown = undefined;
  }
  // The page itself shows more.
  const isSeen = placeOf(activeTab()).kind === "transfers";
  const text = WORKING.has(now.status.state) ? workingText(now.status) : null;
  if (!text || isSeen) {
    hide(task, state);
    return;
  }
  if (state.isClosed || (state.shown === undefined && !isLong(now, state))) return;
  const { fraction } = now.progress;
  const percent = fraction === null ? null : percentOf(fraction);
  if (percent === state.shown) return;
  state.shown = percent;
  notify({
    id: noticeId(task),
    kind: "progress",
    ...text,
    progress: percent === null ? null : percent / 100,
    onOpen: () => navigate.to({ kind: "transfers" }),
  });
}

function tellInBackground(status: OperationStatus): void {
  if (document.hasFocus() || useSettings.getState()["settings.notifyTransfers"] === false) return;
  const text = transferText(status);
  if (!text) return;
  const { t } = useEnvironment.getState().translator;
  const title = t(`operations.background.${status.state === "done" ? "done" : "failed"}`);
  const body = [t(text.text, text.values), text.detail && t(text.detail)].filter(Boolean);
  // Whoever is not told finds everything in the window.
  call("shell.notify", { id: noticeId(status.task), title, body: body.join("\n") }).catch(
    () => undefined,
  );
}

function look(): void {
  const { tasks, own } = useTasks.getState();
  for (const task of own.keys()) {
    const now = tasks.get(task);
    if (!now) continue;
    const isOver = isEnded(now.status.state);
    let state = followed.get(task);
    if (!state || (state.isOver && !isOver)) {
      state = { sinceMs: performance.now(), isOver: false };
      followed.set(task, state);
      // Also when the host has nothing new to say by then.
      if (!isOver) setTimeout(look, LONG_MS);
    }
    if (state.isOver) continue;
    if (!isOver) {
      show(task, now, state);
      continue;
    }
    state.isOver = true;
    // What is said about the end takes its place.
    hide(task, state);
    tellInBackground(now.status);
  }
}

export function tellProgress(): void {
  useTasks.subscribe(look);
  useNavigation.subscribe(look);
  on("shell.notificationActivated", ({ id }) => {
    if (id.startsWith(PREFIX)) navigate.to({ kind: "transfers" });
  });
}
