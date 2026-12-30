// Unpacking, with a question for the password when an archive has one. The password goes to the
// host with the operation and is kept nowhere else.
import type { ItemFailure, ItemRef, Operation, OperationStatus } from "@goodfiles/contracts";
import { HostError } from "../../../core/bridge";
import { showError, showNotice } from "../../../core/notice";
import { useFolder } from "../../folder/store";
import { ask } from "../ask";
import type { Moment } from "../attention";
import { attempt, forgetFailures, type Outcome } from "../perform";
import { isEnded } from "../progress";
import { cancelTask, useTasks } from "../tasks";
import { PasswordDialog } from "./password-dialog";

export interface Archive {
  item: ItemRef;
  name: string;
  path: string;
}

export type How = Omit<
  Extract<Operation, { kind: "extract" }>,
  "kind" | "archives" | "entries" | "password"
>;

const unpack = (archives: readonly Archive[], how: How, password: string | null): Operation => ({
  kind: "extract",
  archives: archives.map(refOf),
  entries: [],
  ...how,
  password,
});

/** Its number in the list means something only while that folder is open. */
function refOf({ item, path }: Archive): ItemRef {
  const isOpen = item.kind === "path" || useFolder.getState().opened?.listing === item.listing;
  return isOpen ? item : { kind: "path", path };
}

const needsPassword = ({ error }: ItemFailure) => error.code === "passwordRequired";
const norm = (path: string | null | undefined) => path?.toLowerCase();

/** Archives of which nothing was unpacked, for lack of the right password. */
export function lockedOf(archives: readonly Archive[], status: OperationStatus): Archive[] {
  const locked = status.failures.filter(needsPassword);
  if (locked.length === 0) return [];
  if (archives.length === 1) return [...archives];
  const paths = new Set(locked.map(({ error }) => norm(error.path)));
  return archives.filter(({ path }) => paths.has(norm(path)));
}

export interface Extracted {
  created: string[];
  /** Those that placed something. */
  done: Outcome[];
  /** Something is missing, and the reader knows it. */
  isIncomplete: boolean;
  /** Their passwords were not asked for, because the reader has gone on to something else. */
  waiting: Archive[];
}

/** Tells what failed, except that no password was given. */
export async function extract(
  archives: readonly Archive[],
  how: How,
  since: Moment,
): Promise<Extracted> {
  const outcome = await attempt(unpack(archives, how, null), { since });
  const locked = lockedOf(archives, outcome.status);
  const outcomes = locked.length < archives.length ? [outcome] : [];
  if (locked.length > 0) {
    await forgetFailures(outcome.status, outcome.status.failures.filter(needsPassword));
  }
  let isIncomplete = false;
  const waiting: Archive[] = [];
  for (const archive of locked) {
    const unlocked = await unlock(archive, how, since);
    if (unlocked === "notAsked") waiting.push(archive);
    else if (unlocked) outcomes.push(unlocked);
    if (!unlocked || unlocked === "notAsked") isIncomplete = true;
  }
  const names = new Map(archives.map(({ path, name }) => [norm(path), name]));
  const done: Outcome[] = [];
  for (const each of outcomes) {
    const { status } = each;
    if (status.hasChanges) done.push(each);
    // Those of the first attempt were asked about.
    const isAsked = each === outcome && locked.length > 0;
    const failures = status.failures.filter((failure) => !isAsked || !needsPassword(failure));
    if (failures.length > 0) report(names, status, failures);
    if (failures.length > 0 || status.state === "cancelled") isIncomplete = true;
  }
  return { created: outcomes.flatMap(({ created }) => created), done, isIncomplete, waiting };
}

function report(
  names: ReadonlyMap<string | undefined, string>,
  { state, hasChanges, failedItems }: OperationStatus,
  [first]: readonly ItemFailure[],
): void {
  if (!first || state === "cancelled") return;
  const { code, path } = first.error;
  const name = names.get(norm(path)) ?? [...names.values()][0] ?? "";
  if (code === "corrupt" && hasChanges) {
    const values = { failed: failedItems };
    showNotice({ kind: "error", text: "operations.archive.partial", values });
  } else if (code === "corrupt" || code === "unsupported") {
    const text = `operations.archive.${code === "corrupt" ? "corrupted" : "unsupported"}`;
    showNotice({ kind: "error", text, values: { name } });
  } else showError(new HostError(first.error));
}

/** Whether the host got past the password, as soon as that is known. */
function isRight(task: number, archive: Archive): Promise<boolean> {
  return new Promise((resolve) => {
    const look = (): boolean => {
      const status = useTasks.getState().tasks.get(task)?.status;
      if (!status) return false;
      const { state, hasChanges, doneBytes } = status;
      const goesOn = hasChanges || doneBytes > 0 || state === "needsDecision" || state === "paused";
      if (!isEnded(state) && !goesOn) return false;
      resolve(lockedOf([archive], status).length === 0);
      return true;
    };
    if (look()) return;
    const stop = useTasks.subscribe(() => {
      if (look()) stop();
    });
  });
}

/** `null` when the reader gives up. */
async function unlock(
  archive: Archive,
  how: How,
  since: Moment,
): Promise<Outcome | "notAsked" | null> {
  for (let wrong = false; ; wrong = true) {
    let trial: { task: number; outcome: Promise<Outcome> } | null = null;
    let gaveUp = false;
    const check = async (password: string): Promise<boolean> => {
      const { task, outcome } = await start(unpack([archive], how, password), since);
      trial = { task, outcome };
      if (gaveUp) void cancelTask(task);
      if (await isRight(task, archive)) return true;
      trial = null;
      await forgetFailures((await outcome).status);
      return false;
    };
    const answer = await ask(
      (asking) => (
        <PasswordDialog
          asking={asking}
          name={archive.name}
          wrong={wrong}
          check={check}
          onCancel={() => {
            gaveUp = true;
            if (trial) void cancelTask(trial.task);
          }}
        />
      ),
      since,
    );
    if (answer === null) return "notAsked";
    // Not by the answer: another question may have taken the place of this one meanwhile.
    const running = trial as { outcome: Promise<Outcome> } | null;
    if (gaveUp || !running) return null;
    const outcome = await running.outcome;
    if (lockedOf([archive], outcome.status).length === 0) return outcome;
    await forgetFailures(outcome.status);
  }
}

/** Resolves when the host has taken it, and not when it has ended. */
function start(
  operation: Operation,
  since: Moment,
): Promise<{ task: number; outcome: Promise<Outcome> }> {
  return new Promise((resolve, reject) => {
    // Later than this function returns, so that the outcome exists by then.
    const outcome = attempt(operation, { onStart: (task) => resolve({ task, outcome }), since });
    outcome.catch(reject);
  });
}
