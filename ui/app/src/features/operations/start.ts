// Operations that begin in this window. Apart from the list of all, because the start of the
// interface does without questions and notices.
import type { Operation, TaskId } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { type Moment, moment } from "./attention";
import { watchConflicts } from "./conflict/store";
import { tellProgress } from "./progress-notice";
import { useTasks } from "./tasks";

let following = false;

export async function startOperation(operation: Operation, since = moment()): Promise<TaskId> {
  const { task } = await call("ops.start", { operation, origin: { kind: "user" } });
  return adopt(task, since);
}

/** This window asks about it and tells how far it is. */
export function adopt(task: TaskId, since: Moment): TaskId {
  if (!following) {
    following = true;
    watchConflicts();
    tellProgress();
  }
  useTasks.setState(({ own }) => ({ own: new Map(own).set(task, since) }));
  return task;
}
