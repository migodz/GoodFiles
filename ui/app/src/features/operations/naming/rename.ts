// Says a new name to the host, once it has been typed and confirmed.
import type { ItemRef, Operation } from "@goodfiles/contracts";
import { HostError } from "../../../core/bridge";
import { childPath } from "../../folder/path";
import { useFolder } from "../../folder/store";
import type { Moment } from "../attention";
import { parentPath } from "../paths";
import { attempt, selectCreated, tell } from "../perform";
import { forgetName, type Naming } from "./store";

/** The list can take a moment to show a new name after the operation has ended. */
const PATIENCE_MS = 2000;

/** By its path when the list that it was in is closed. */
async function refOf(
  { listing, entry }: Naming,
  path: Promise<string | undefined>,
): Promise<ItemRef> {
  if (useFolder.getState().opened?.listing === listing) return { kind: "entry", listing, entry };
  const known = await path;
  if (known === undefined) throw new HostError({ code: "notFound" });
  return { kind: "path", path: known };
}

/** The new names that are being given, the last one of each item, and its path afterwards. */
const giving = new Map<string, Promise<string | undefined>>();

/** One after another: the second name is given to an item that has the first one already. */
export async function rename(naming: Naming, since: Moment, isSelected: boolean): Promise<void> {
  const key = `${naming.listing} ${naming.entry}`;
  const before = giving.get(key);
  const own = (before ?? Promise.resolve(undefined))
    .catch(() => undefined)
    // After a first name that was not given, it is still where it was before that.
    .then((path) => carryOut(naming, before ? path : naming.path, since, isSelected))
    .finally(() => {
      if (giving.get(key) === own) giving.delete(key);
    });
  giving.set(key, own);
  await own;
}

/** The answer is the path of the item, whether it has the new name or not. */
async function carryOut(
  naming: Naming,
  at: Promise<string | undefined> | string | undefined,
  since: Moment,
  isSelected: boolean,
): Promise<string | undefined> {
  const { name } = naming;
  const path = Promise.resolve(at);
  try {
    const operation: Operation = {
      kind: "rename",
      changes: [{ item: await refOf(naming, path), newName: name }],
    };
    const outcome = await attempt(operation, { since, onDenied: () => forgetName(naming) });
    tell(operation, outcome);
    if (isSelected) selectCreated(outcome);
    const known = await path;
    if (outcome.status.state !== "done") return known;
    await isListed(naming);
    return known && childPath(parentPath(known), name);
  } finally {
    forgetName(naming);
  }
}

/** Once the list has the new name, or is another one. */
function isListed({ listing: id, entry, name }: Naming): Promise<void> {
  return new Promise((resolve) => {
    const look = () => {
      const { listing } = useFolder.getState();
      const found = listing?.id === id ? listing.entry(entry) : null;
      if (found && found.name !== name) return;
      stop();
      clearTimeout(timer);
      resolve();
    };
    const stop = useFolder.subscribe(look);
    const timer = setTimeout(() => {
      stop();
      resolve();
    }, PATIENCE_MS);
    look();
  });
}
