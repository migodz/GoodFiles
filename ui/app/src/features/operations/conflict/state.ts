// Which operation is asked about, and what was answered.
import type { TaskId } from "@goodfiles/contracts";
import { create } from "zustand";

interface Conflicts {
  open: boolean;
  task: TaskId | null;
  /** Nothing has been written yet: closing gives up the whole operation. */
  before: boolean;
  /** Another number each time that it opens. */
  time: number;
  /** `Conflict::id` of this operation. */
  answered: ReadonlySet<number>;
}

export const useConflicts = create<Conflicts>(() => ({
  open: false,
  task: null,
  before: false,
  time: 0,
  answered: new Set(),
}));
