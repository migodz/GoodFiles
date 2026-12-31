// Updates of the application: how they stand, and the restart that installs one.
import type { UpdateStatus } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { notify } from "../../core/notice";
import { codeOf, isMissing } from "./host-errors";
import { ENDED } from "./journal";

interface State {
  /** `null` until it is read. */
  status: UpdateStatus | null;
  /** The host cannot update itself. */
  unavailable: boolean;
  restarting: boolean;
  /** Restarts as soon as nothing is transferred any more. */
  waiting: boolean;
}

export const useUpdate = create<State>(() => ({
  status: null,
  unavailable: false,
  restarting: false,
  waiting: false,
}));
const { getState, setState } = useUpdate;

const isBusy = (status: UpdateStatus | null) =>
  status?.state === "checking" || status?.state === "downloading";

/** Counts the events, because one can overtake the answer to a request. */
let heard = 0;
/** The channel has changed while something else was going on. */
let checkLater = false;

function show(status: UpdateStatus): void {
  setState({ status, unavailable: false });
  if (status.state !== "ready") stopWaiting();
  if (checkLater && !isBusy(status)) void checkForUpdate();
}

on("app.updateStatusChanged", (status) => {
  heard += 1;
  show(status);
});
on("ops.statusChanged", ({ state }) => {
  if (getState().waiting && ENDED.has(state)) void restartIfDone();
});

/** `failed` is what a failure looks like. */
async function ask(request: () => Promise<UpdateStatus>, failed: UpdateStatus): Promise<void> {
  const before = heard;
  try {
    const status = await request();
    if (heard === before) show(status);
  } catch (error) {
    if (isMissing(error)) setState({ status: null, unavailable: true });
    else if (heard === before) show(failed);
  }
}

export const readUpdateStatus = (): Promise<void> =>
  ask(() => call("app.updateStatus"), { state: "idle" });

export function checkForUpdate(): Promise<void> {
  checkLater = false;
  return ask(() => call("app.checkForUpdate"), { state: "checkFailed" });
}

export const downloadUpdate = (version: string): Promise<void> =>
  ask(() => call("app.downloadUpdate"), { state: "installFailed", version });

/** Another channel can have another version. */
export async function channelChanged(): Promise<void> {
  const { status, unavailable } = getState();
  if (unavailable) return;
  if (isBusy(status)) checkLater = true;
  else await checkForUpdate();
}

const unfinished = async (): Promise<number> => {
  const { items } = await call("ops.list");
  return items.filter(({ state }) => !ENDED.has(state)).length;
};

/** `left` is the number of transfers in the way. The host can know of one that has just begun. */
async function tryRestart(wanted: () => boolean): Promise<{ left: number; refused?: boolean }> {
  try {
    // Without an answer the host decides below.
    const left = await unfinished().catch(() => 0);
    if (left > 0 || !wanted()) return { left };
    await call("app.installUpdate");
  } catch (error) {
    if (codeOf(error) === "inUse") {
      return { left: Math.max(1, await unfinished().catch(() => 1)), refused: true };
    }
    notify({ id: "update-failed", kind: "error", text: "settings.about.installFailed" });
    void readUpdateStatus();
  }
  return { left: 0 };
}

/** Restarts, or answers how many transfers have to end before. 0 also when it failed. */
export async function restart(): Promise<number> {
  setState({ restarting: true });
  const { left } = await tryRestart(() => true);
  setState({ restarting: false });
  return left;
}

const AGAIN_MS = 1000;
let trying = false;
let again: ReturnType<typeof setTimeout> | undefined;

async function restartIfDone(): Promise<void> {
  clearTimeout(again);
  // Another one can end while they are counted.
  if (trying) {
    again = setTimeout(restartIfDone, AGAIN_MS);
    return;
  }
  trying = true;
  const { left, refused } = await tryRestart(() => getState().waiting);
  trying = false;
  if (left === 0) stopWaiting();
  // No event may follow that says when to try.
  else if (refused && getState().waiting) again = setTimeout(restartIfDone, AGAIN_MS);
}

/** Restarts after the last transfer, until `stopWaiting`. */
export function restartWhenDone(): Promise<void> {
  setState({ waiting: true });
  return restartIfDone();
}

export function stopWaiting(): void {
  clearTimeout(again);
  setState({ waiting: false });
}
