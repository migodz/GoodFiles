// Deleting: into the recycle bin where there is one, and otherwise only after a question.
import type { ItemFailure, ItemRef, Operation, OperationStatus } from "@goodfiles/contracts";
import { useEnvironment } from "../../core/environment";
import { locationOf, useLocations } from "../../core/locations";
import { notify } from "../../core/notice";
import { setSetting, useSettings } from "../../core/settings";
import { ask } from "./ask";
import { type Moment, moment } from "./attention";
import { DeleteDialog, type Doomed, RecycleDialog } from "./delete-dialog";
import { pathSteps } from "./paths";
import { allFailures, attempt, forgetFailures, perform, tell } from "./perform";
import {
  countSelected,
  entriesNamed,
  openedFolder,
  type SelectedEntry,
  selectedBytes,
  selectedEntries,
  selectedKinds,
  selectedRefs,
} from "./selected";
import { undoable } from "./undo";

const SHOWN = 3;

const doomed = (entry: SelectedEntry, item: ItemRef): Doomed => ({
  item,
  id: entry.path,
  name: entry.name,
  kind: entry.kind,
  modifiedMs: entry.modifiedMs ?? 0,
  size: entry.kind === "folder" ? null : entry.size,
});

/** Why it does not go to the recycle bin, as far as that is not what was asked for. */
function describe({ path, isNetwork }: { path: string; isNetwork: boolean }): string {
  const { t } = useEnvironment.getState().translator;
  const locations = useLocations.getState().items;
  const drive = locationOf(path, locations);
  if (isNetwork || drive?.kind === "network") {
    const location = pathSteps(path, locations).at(-1) ?? path;
    return t("operations.deleteOnNetwork", { location });
  }
  if (drive?.kind === "removable") {
    return t("operations.deleteOnRemovable", { location: drive.label });
  }
  return t("operations.deleteHint");
}

export async function deletePermanently(): Promise<void> {
  const since = moment();
  const folder = openedFolder();
  // What is selected when the question is asked, not when it is answered.
  const items = selectedRefs();
  if (!folder || items.length === 0) return;
  const shown = selectedEntries(SHOWN).map((entry, i) => doomed(entry, items[i] as ItemRef));
  const count = countSelected();
  const total = selectedKinds().has("folder") ? items : selectedBytes();
  const description = describe(folder);
  const yes = await ask(
    (asking) => (
      <DeleteDialog
        asking={asking}
        items={shown}
        count={count}
        description={description}
        total={total}
      />
    ),
    since,
  );
  if (yes) await perform({ kind: "deletePermanently", items });
}

export async function recycle(): Promise<void> {
  const since = moment();
  const folder = openedFolder();
  if (!folder) return;
  if (!folder.hasRecycleBin) return deletePermanently();
  const refs = selectedRefs();
  const items = refs.filter((item) => !leaving.has(keyOf(item)));
  if (items.length === 0 || !(await mayRecycle(items, refs, since))) return;
  const keys = items.map(keyOf);
  for (const key of keys) leaving.add(key);
  try {
    await moveToBin(items, since);
  } finally {
    for (const key of keys) leaving.delete(key);
  }
}

/** On their way to the recycle bin: they can still be in the list when Delete is pressed again. */
const leaving = new Set<string>();
const keyOf = (item: ItemRef) =>
  item.kind === "path" ? item.path : `${item.listing} ${item.entry}`;

async function moveToBin(items: ItemRef[], since: Moment): Promise<void> {
  const operation: Operation = { kind: "recycle", items };
  const outcome = await attempt(operation, { since });
  const { status } = outcome;
  if (status.state === "cancelled") return;
  const isRefused = ({ error }: ItemFailure) =>
    error.code === "noRecycleBin" && Boolean(error.path);
  const all = await allFailures(status);
  const refused = all.filter(isRefused);
  if (refused.length === 0) return tell(operation, outcome);
  const others = all.filter((failure) => !isRefused(failure));
  if (others.length > 0) tell(operation, outcome, others);
  const paths = refused.flatMap(({ error }) => error.path ?? []);
  const deleted = await deleteRefused(paths, since);
  if (deleted === "notAsked") return offerToDelete(paths, status, refused);
  // They were deleted, or given up.
  await forgetFailures(status, refused);
  // The others can still be taken back. What went wrong is more important.
  const hasFailed = others.length > 0 || (deleted !== null && deleted.state !== "done");
  if (hasFailed || status.doneItems === 0) return;
  const values = { count: status.doneItems };
  notify({ kind: "success", text: "operations.done.recycled", values, ...undoable(outcome) });
}

/** The reader is busy with something else, and asks for the question when it suits them. */
function offerToDelete(
  paths: readonly string[],
  status: OperationStatus,
  refused: readonly ItemFailure[],
): void {
  const run = async () => {
    if ((await deleteRefused(paths, moment())) !== "notAsked") {
      await forgetFailures(status, refused);
    }
  };
  notify({
    kind: "error",
    text: "operations.deleteRefused",
    values: { count: paths.length },
    action: { text: "operations.command.deletePermanently", run },
  });
}

/** Asks first when the settings say so. */
async function mayRecycle(
  items: readonly ItemRef[],
  refs: readonly ItemRef[],
  since: Moment,
): Promise<boolean> {
  if (useSettings.getState()["operations.confirmRecycle"] !== true) return true;
  // Without those that are on their way already, although they are still selected.
  const wanted = new Set(items);
  const shown = selectedEntries(refs.length - items.length + SHOWN)
    .map((entry, i) => ({ entry, item: refs[i] as ItemRef }))
    .filter(({ item }) => wanted.has(item))
    .slice(0, SHOWN)
    .map(({ entry, item }) => doomed(entry, item));
  const isAll = refs.length === items.length;
  const total = isAll && !selectedKinds().has("folder") ? selectedBytes() : items;
  let again = true;
  const yes = await ask(
    (asking) => (
      <RecycleDialog
        asking={asking}
        items={shown}
        count={items.length}
        total={total}
        onAsk={(value) => {
          again = value;
        }}
      />
    ),
    since,
  );
  if (yes && !again) await setSetting("operations.confirmRecycle", false);
  return yes === true;
}

/**
 * The recycle bin did not take them, so they are only deleted after another question. `null` when
 * the answer is no.
 */
async function deleteRefused(
  paths: readonly string[],
  since: Moment,
): Promise<OperationStatus | "notAsked" | null> {
  if (paths.length === 0) return null;
  const known = new Map(entriesNamed(paths).map((entry) => [entry.path, entry]));
  const items = paths.map((path): ItemRef => ({ kind: "path", path }));
  const shown = paths.slice(0, SHOWN).map((path, i): Doomed => {
    const entry = known.get(path);
    const item = items[i] as ItemRef;
    const name = path.slice(path.lastIndexOf("\\") + 1);
    return entry
      ? doomed(entry, item)
      : { item, id: path, name, kind: "other", modifiedMs: 0, size: null };
  });
  const description = useEnvironment.getState().translator.t("operations.deleteTooLarge");
  const yes = await ask(
    (asking) => (
      <DeleteDialog
        asking={asking}
        items={shown}
        count={paths.length}
        description={description}
        total={items}
      />
    ),
    since,
  );
  if (yes === null) return "notAsked";
  return yes ? (await perform({ kind: "deletePermanently", items })).status : null;
}
