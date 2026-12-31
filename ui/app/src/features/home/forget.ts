// Takes files and folders off the lists of what was used, and brings them back.
import { call } from "../../core/bridge";
import { closeNotice, notify, showError, useNotices } from "../../core/notice";
import { announce } from "./announcer";
import { onKeepsRecent } from "./keeps";

/** What the notice on screen would bring back. */
interface Removed {
  notice: string;
  count: number;
  /** One for every removal, for `library.restoreRecent`. */
  forgotten: readonly string[];
}
let removed: Removed | null = null;

const isShown = ({ notice }: Removed): boolean =>
  useNotices.getState().notices.some(({ id, leaving }) => id === notice && !leaving);

async function restore({ forgotten, count }: Removed): Promise<void> {
  const answers = await Promise.allSettled(
    forgotten.map((each) => call("library.restoreRecent", { forgotten: each })),
  );
  const failure = answers.find((answer) => answer.status === "rejected");
  if (failure) showError(failure.reason);
  else announce("home.restored", { count });
}

/** Removes only the records. The files stay where they are. */
export async function forget(paths: readonly string[]): Promise<void> {
  const { forgotten } = await call("library.forgetRecent", { paths: [...paths] });
  // A second press came before the list had changed.
  if (forgotten === null) return;
  const before = removed && isShown(removed) ? removed : null;
  const all = {
    count: (before?.count ?? 0) + paths.length,
    forgotten: [...(before?.forgotten ?? []), forgotten],
  };
  const notice = notify({
    // Several in a row are one notice, which brings all of them back.
    ...(before && { id: before.notice }),
    kind: "success",
    text: "home.removed",
    values: { count: all.count },
    action: { text: "home.undo", run: () => restore({ ...all, notice }) },
  });
  removed = { ...all, notice };
}

/** The host cannot bring anything back any more. */
export function dropRemoved(): void {
  if (removed) closeNotice(removed.notice);
  removed = null;
}

onKeepsRecent((keeps) => keeps || dropRemoved());
