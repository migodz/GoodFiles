import type { Operation } from "@goodfiles/contracts";
import { useEffect, useMemo, useRef } from "react";
import { create, useStore } from "zustand";
import { replaceContent } from "../../core/content";
import { useText } from "../../core/environment";
import { focusPage } from "../../core/focus";
import { useLocations } from "../../core/locations";
import { showError, showNotice } from "../../core/notice";
import { Page } from "../operations/page";
import { parentPath, stepsTo } from "../operations/paths";
import { allFailures, attempt, type Outcome, selectWhenListed, tell } from "../operations/perform";
import { cancelTask } from "../operations/tasks";
import { undoable } from "../operations/undo";
import { followNames, type NameCheck } from "./check";
import { NameList } from "./name-list";
import { RulePanel } from "./rule-panel";
import type { RuleSpec } from "./rules";
import { actionsOf, allImages, createSession, type RenameItem, type SessionStore } from "./session";

interface Shown {
  apply: () => void;
  close: () => void;
}

/** What the shortcuts work on: the page that is on screen. */
export const useShown = create<{ page: Shown | null }>(() => ({ page: null }));

/** Shows new names for the items instead of the folder that is open, until they are applied. */
export function openBatchRename(items: readonly RenameItem[], rules?: readonly RuleSpec[]): void {
  const session = createSession(items, rules);
  const restore = replaceContent(() => <BatchRename session={session} close={close} />);
  function close(): void {
    // Once the page from before is there again. In another tab, the keyboard stays where it is.
    if (restore()) requestAnimationFrame(focusPage);
  }
}

async function apply(session: SessionStore, check: NameCheck, close: () => void): Promise<void> {
  const { applying, unchecked } = session.getState();
  if (applying) return;
  session.setState({ applying: true });
  try {
    const checked = await check.again();
    // Nobody has seen yet what is wrong with them.
    if (!checked || unchecked) return;
    // Then people look at the names once more.
    if (checked.gone.size > 0) return actionsOf(session).leaveOut(checked.gone);
    if (checked.marks.size > 0 || checked.changes.length === 0) return;
    const operation: Operation = { kind: "rename", changes: [...checked.changes] };
    const outcome = await attempt(operation, { onStart: (task) => session.setState({ task }) });
    const { state, hasChanges } = outcome.status;
    // The rights were not given. The rules stay for another try.
    if (state === "cancelled" && !hasChanges && !stopped.has(session)) return;
    close();
    await showRenamed(operation, outcome);
  } catch (error) {
    showError(error);
  } finally {
    session.setState({ applying: false, task: null });
  }
}

/** Closed while the names were being applied. */
const stopped = new WeakSet<SessionStore>();

/** Stops the names that are being applied. The page then closes as soon as that has ended. */
function leave(session: SessionStore, close: () => void): void {
  const { applying, task } = session.getState();
  if (!applying) close();
  else if (task !== null) {
    stopped.add(session);
    void cancelTask(task);
  }
}

/** Back in the folder. What was not renamed is selected, or else what was. */
async function showRenamed(operation: Operation, outcome: Outcome): Promise<void> {
  const { state, doneItems, failedItems, hasChanges } = outcome.status;
  const failures = await allFailures(outcome.status);
  const left = failures.flatMap(({ error }) => error.path ?? []);
  selectWhenListed(left.length > 0 ? left : outcome.created);
  if (state === "cancelled" && hasChanges) {
    const values = { count: doneItems };
    showNotice({ kind: "info", text: "rename.stopped", values, ...undoable(outcome) });
    return;
  }
  if (state !== "partial" || doneItems === 0) {
    tell(operation, outcome);
    return;
  }
  const values = { done: doneItems, failed: failedItems };
  showNotice({ kind: "error", text: "rename.partial", values, ...undoable(outcome) });
}

function BatchRename({ session, close }: { session: SessionStore; close: () => void }) {
  const { t } = useText();
  const items = useStore(session, (state) => state.items);
  const locations = useLocations((state) => state.items);
  const actions = useMemo(() => actionsOf(session), [session]);
  const scroller = useRef<HTMLDivElement>(null);
  const check = useRef<NameCheck>(null);

  const page = useMemo(
    () => ({
      apply: () => void (check.current && apply(session, check.current, close)),
      close: () => leave(session, close),
    }),
    [session, close],
  );
  useEffect(() => {
    const following = followNames(session, () => undefined);
    check.current = following;
    useShown.setState({ page });
    return () => {
      following.stop();
      useShown.setState({ page: null });
    };
  }, [session, page]);

  const folder = parentPath(items[0]?.path ?? "");
  const steps = stepsTo(folder, locations);
  const [here, ...above] = steps.toReversed();
  const kind = allImages(items) ? "rename.descriptionImages" : "rename.description";
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keys that work wherever the keyboard is
    <div
      style={{ display: "contents" }}
      onKeyDown={(event) => {
        // A text field keeps this key from the shortcuts of the window.
        if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing)
          return;
        event.preventDefault();
        page.close();
      }}
    >
      <Page
        title={t("rename.title")}
        description={t(kind, { count: items.length })}
        parents={above
          .toReversed()
          .map(({ label, path }) => ({ label, place: { kind: "folder", path } }))}
        here={here?.label ?? folder}
        scroller={scroller}
        aside={<RulePanel session={session} actions={actions} page={page} />}
      >
        <NameList session={session} actions={actions} scroller={scroller} />
      </Page>
    </div>
  );
}
