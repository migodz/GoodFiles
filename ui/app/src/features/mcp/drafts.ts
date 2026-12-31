import { type Dispatch, type SetStateAction, useEffect, useState } from "react";
import { has } from "./queue";
import { useRequests } from "./requests";

/** What was chosen in dialogs that were closed without an answer, by request. */
const drafts = new Map<string, unknown>();

/** State of the dialog of a request, which is still there when it opens again. */
export function useDraft<T>(id: string, initial: () => T): [T, Dispatch<SetStateAction<T>>] {
  const [draft, setDraft] = useState(() => (drafts.get(id) as T | undefined) ?? initial());
  useEffect(() => {
    drafts.set(id, draft);
    for (const old of drafts.keys()) {
      if (!has(useRequests.getState(), old)) drafts.delete(old);
    }
  }, [id, draft]);
  return [draft, setDraft];
}
