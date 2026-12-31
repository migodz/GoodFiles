import type { Operation, TaskId } from "@goodfiles/contracts";
import { useEffect, useMemo, useRef } from "react";
import { useStore } from "zustand";
import { replaceContent } from "../../core/content";
import { useText } from "../../core/environment";
import { focusPage } from "../../core/focus";
import { useLocations } from "../../core/locations";
import { notify, showError } from "../../core/notice";
import { hasGoneOn } from "../operations/attention";
import { Page } from "../operations/page";
import { parentPath, stepsTo } from "../operations/paths";
import { allFailures, attempt, type Outcome, selectWhenListed, tell } from "../operations/perform";
import { type Chosen, selectedItems } from "../operations/selected";
import { cancelTask } from "../operations/tasks";
import { undoable } from "../operations/undo";
import { followNames, type NameCheck } from "./check";
import { NameList } from "./name-list";
import { RulePanel } from "./rule-panel";
import type { RuleSpec } from "./rules";
import { actionsOf, allImages, createSession, type RenameItem, type SessionStore } from "./session";
import { isShown, useShown } from "./shown";

export async function openForSelected(of: Chosen): Promise<void> {
  const items = (await selectedItems(of)).map(
    ({ path, name, kind, modifiedMs }): RenameItem => ({
      // The numbers of the entries end with the list, which the new page replaces.
      item: { kind: "path", path },
      path,
      name,
      kind,
      modifiedMs,
    }),
  );
  if (items.length > 0 && !hasGoneOn(of.since) && !isShown()) openBatchRename(items);
}

/** Shows new names for the items instead of the folder that is open, until they are applied. */
export function openBatchRename(items: readonly RenameItem[], rules?: readonly RuleSpec[]): void {
  const session = createSession(items, rules);
  const restore = replaceContent(() => <BatchRename session={session} close={close} />);
  function close(): void {
    // Once the page from before is there again. In another tab, the keyboard stays where it is.
    // Nor is it taken from what the reader has turned to while the names were applied.
    const isFree = () => document.activeElement === document.body;
    if (restore()) requestAnimationFrame(() => isFree() && focusPage());
  }
}

async function apply(session: SessionStore, check: NameCheck, close: () => void): Promise<void> {
  const { applying, unchecked } = session.getState();
  if (applying) return;
  session.setState({ applying: true });
  try {
    const checked = await check.again();
    // Closed meanwhile.
    if (stopped.has(session)) return;
    // Nobody has seen yet what is wrong with them.
    if (!checked || unchecked) return;
    // Then people look at the names once more.
    if (checked.gone.size > 0) return actionsOf(session).leaveOut(checked.gone);
    if (checked.marks.size > 0 || checked.changes.length === 0) return;
    const operation: Operation = { kind: "rename", changes: [...checked.changes] };
    begun.add(session);
    const onStart = (task: TaskId) => {
      session.setState({ task });
      if (stopped.has(session)) void cancelTask(task);
    };
    const outcome = await attempt(operation, { onStart });
    const { state, hasChanges } = outcome.status;
    // The rights were not given. The rules stay for another try.
    if (state === "cancelled" && !hasChanges && !stopped.has(session)) return;
    close();
    await showRenamed(operation, outcome);
  } catch (error) {
    showError(error);
    // The page is still there, also after somebody tried to leave it.
    stopped.delete(session);
  } finally {
    begun.delete(session);
    session.setState({ applying: false, task: null });
  }
}

/** Given up while the names were checked for the last time, or while they were being applied. */
const stopped = new WeakSet<SessionStore>();
/** The host has been told to apply them. */
const begun = new WeakSet<SessionStore>();

/** Stops the names that are being applied. The page then closes as soon as that has ended. */
function leave(session: SessionStore, close: () => void): void {
  const { applying, task } = session.getState();
  if (applying) stopped.add(session);
  if (!begun.has(session)) close();
  else if (task !== null) void cancelTask(task);
}

/** Back in the folder. What was not renamed is selected, or else what was. */
async function showRenamed(operation: Operation, outcome: Outcome): Promise<void> {
  const { state, doneItems, failedItems, hasChanges } = outcome.status;
  const failures = await allFailures(outcome.status);
  const left = failures.flatMap(({ error }) => error.path ?? []);
  selectWhenListed(left.length > 0 ? left : outcome.created);
  if (state === "cancelled" && hasChanges) {
    const values = { count: doneItems };
    notify({ kind: "info", text: "rename.stopped", values, ...undoable(outcome) });
    return;
  }
  const isPartial = state === "partial" && doneItems > 0;
  const isDenied = failures.some(({ error }) => error.code === "accessDenied");
  // In a notice of its own that offers to go on as an administrator, beside the one to undo.
  if (!isPartial || isDenied) tell(operation, outcome);
  if (!isPartial) return;
  const values = { done: doneItems, failed: failedItems };
  notify({ kind: "error", text: "rename.partial", values, ...undoable(outcome) });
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
        asideKind="rules"
        aside={<RulePanel session={session} actions={actions} page={page} />}
      >
        <NameList session={session} actions={actions} scroller={scroller} />
      </Page>
    </div>
  );
}
