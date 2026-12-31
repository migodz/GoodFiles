// What the commands for archives do.
import type { ItemRef } from "@goodfiles/contracts";
import { call } from "../../../core/bridge";
import { navigate } from "../../../core/navigation";
import { notify } from "../../../core/notice";
import { nextRequest } from "../../../core/requests";
import { childPath } from "../../folder/path";
import { ask } from "../ask";
import { hasGoneOn, type Moment, moment } from "../attention";
import { archiveName, unpackedName } from "../new-names";
import { noticeId } from "../notice-id";
import { parentPath } from "../paths";
import { perform, selectCreated } from "../perform";
import { type Chosen, selectedEntries, selectedItems, selectedRefs } from "../selected";
import { shortName } from "../short-name";
import { undoable } from "../undo";
import { CompressDialog, type Wanted } from "./compress-dialog";
import { type Destination, ExtractDialog } from "./extract-dialog";
import { type Archive, type Extracted, extract } from "./unlock";

const nameOf = (path: string) => path.slice(path.lastIndexOf("\\") + 1);

/** What is selected, where that is, and what an archive of it is called. */
async function sourceOf(of: Chosen) {
  const items = selectedRefs(of);
  const named = selectedEntries(of, 2).map(({ name, kind }) => ({
    name,
    isFolder: kind === "folder",
  }));
  const only = named.length === 1 ? named[0]?.name : undefined;
  const [first] = await selectedItems(of, 1);
  if (!first) return null;
  const folder = parentPath(first.path);
  return { folder, only, items, name: archiveName(named, folder) };
}

const pack = async (items: ItemRef[], wanted: Wanted, since: Moment): Promise<void> =>
  selectCreated(await perform({ kind: "compress", items, ...wanted }, since));

/** Into a ZIP file beside what is selected, without a question. */
export async function compress(of: Chosen): Promise<void> {
  const what = await sourceOf(of);
  if (!what) return;
  const archive = childPath(what.folder, `${what.name}.zip`);
  await pack(what.items, { archive, level: "normal", password: null }, of.since);
}

export async function compressAs(of: Chosen): Promise<void> {
  const { since } = of;
  const what = await sourceOf(of);
  if (!what) return;
  let wanted: Wanted | null = null;
  const confirm = (answer: Wanted) => {
    wanted = answer;
  };
  const yes = await ask(
    (asking) => <CompressDialog asking={asking} {...what} onConfirm={confirm} />,
    since,
  );
  if (yes && wanted) await pack(what.items, wanted, since);
}

const selectedArchives = async (of: Chosen): Promise<Archive[]> =>
  (await selectedItems(of)).map(({ item, name, path }) => ({ item, name, path }));

/** Each archive for itself: into a new folder, when it would leave several items lying about. */
export async function extractHere(of: Chosen): Promise<void> {
  await unpackHere(await selectedArchives(of), of.since);
}

async function unpackHere(archives: readonly Archive[], since: Moment): Promise<void> {
  // Those in a library can lie in several folders.
  const targets = [...new Set(archives.map(({ path }) => parentPath(path)))];
  const [target] = targets;
  if (!target) return;
  const several = await Promise.all(archives.map(leavesSeveral));
  const all: Extracted = { created: [], done: [], isIncomplete: false, waiting: [] };
  for (const here of targets) {
    for (const ownFolder of [true, false]) {
      const those = archives.filter(
        ({ path }, i) => several[i] === ownFolder && parentPath(path) === here,
      );
      if (those.length === 0) continue;
      const how = { target: here, ownFolder, onConflict: "keepBoth" } as const;
      const part = await extract(those, how, since);
      all.created.push(...part.created);
      all.done.push(...part.done);
      all.waiting.push(...part.waiting);
      all.isIncomplete ||= part.isIncomplete;
    }
  }
  const [folder] = all.created;
  showExtracted(all, archives.length === 1 && several[0] && folder ? folder : target);
  offerToUnlock(all.waiting, (later) => unpackHere(all.waiting, later));
}

/** The reader is busy with something else, and gives the password when it suits them. */
function offerToUnlock(
  archives: readonly Archive[],
  again: (since: Moment) => Promise<void>,
): void {
  const [first] = archives;
  if (!first) return;
  notify({
    kind: "error",
    text: "operations.archive.locked",
    values: { count: archives.length, name: shortName(first.name) },
    action: { text: "operations.archive.enterPassword", run: () => again(moment()) },
  });
}

async function leavesSeveral({ item }: Archive): Promise<boolean> {
  try {
    const { version, preview } = await call("media.preview", { item, request: nextRequest() });
    if (preview.kind !== "archive" || preview.namesEncrypted) return true;
    const { total } = await call("media.archiveEntries", {
      item,
      version,
      folder: "",
      offset: 0,
      limit: 1,
      password: null,
      request: nextRequest(),
    });
    return total !== 1;
  } catch {
    return true;
  }
}

function showExtracted({ created, done, isIncomplete }: Extracted, target: string): void {
  const [first] = done;
  if (!first) return;
  selectCreated({ ...first, created });
  if (isIncomplete) return;
  const values = { folder: nameOf(target) || target };
  // One press undoes everything or is not offered.
  const undo = done.length === 1 && undoable(first);
  notify({
    id: noticeId(first.status.task),
    kind: "success",
    text: "operations.archive.extracted",
    values,
    ...undo,
  });
}

export async function extractTo(of: Chosen): Promise<void> {
  const { since } = of;
  const [archive] = await selectedArchives(of);
  if (!archive) return;
  const folder = parentPath(archive.path);
  let destination = null as Destination | null;
  const target = childPath(folder, unpackedName(archive.name));
  const yes = await ask(
    (asking) => (
      <ExtractDialog
        asking={asking}
        archive={archive}
        folder={folder}
        target={target}
        onConfirm={(answer) => {
          destination = answer;
        }}
      />
    ),
    since,
  );
  if (yes && destination) await unpackTo(archive, destination, since);
}

async function unpackTo(archive: Archive, destination: Destination, since: Moment): Promise<void> {
  const how = { target: destination.target, ownFolder: false, onConflict: null };
  const extracted = await extract([archive], how, since);
  offerToUnlock(extracted.waiting, (later) => unpackTo(archive, destination, later));
  const [done] = extracted.done;
  if (!done) return;
  // Another place may have been chosen when the first one was full.
  const path = done.status.operation.target ?? destination.target;
  showExtracted(extracted, path);
  // Whoever has gone on to something else keeps it.
  if (destination.openWhenDone && !hasGoneOn(since)) navigate.to({ kind: "folder", path });
}
