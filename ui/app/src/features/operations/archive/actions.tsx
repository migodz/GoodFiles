// What the commands for archives do.
import type { ItemRef } from "@goodfiles/contracts";
import { call } from "../../../core/bridge";
import { activeTab, navigate, placeOf } from "../../../core/navigation";
import { showNotice } from "../../../core/notice";
import { childPath } from "../../folder/path";
import { ask } from "../ask";
import { archiveName, hasSeveralAtTop, unpackedName } from "../new-names";
import { perform, selectCreated } from "../perform";
import { openedFolder, selectedEntries, selectedRefs } from "../selected";
import { undoOf } from "../undo";
import { CompressDialog, type Wanted } from "./compress-dialog";
import { type Destination, ExtractDialog } from "./extract-dialog";
import { type Archive, type Extracted, extract } from "./unlock";

const nameOf = (path: string) => path.slice(path.lastIndexOf("\\") + 1);

/** What is selected, and what an archive of it is called. */
function chosen() {
  const folder = openedFolder()?.path;
  if (!folder) return null;
  const named = selectedEntries(2).map(({ name, kind }) => ({ name, isFolder: kind === "folder" }));
  const only = named.length === 1 ? named[0]?.name : undefined;
  return { folder, only, items: selectedRefs(), name: archiveName(named, folder) };
}

async function pack(items: ItemRef[], wanted: Wanted): Promise<void> {
  const outcome = await perform({ kind: "compress", items, ...wanted });
  selectCreated(outcome);
  if (outcome.status.state !== "done") return;
  // The host chooses another name when this one is taken.
  const values = { name: nameOf(outcome.created[0] ?? wanted.archive) };
  const undo = undoOf(outcome.status.operation);
  showNotice({ kind: "success", text: "operations.archive.compressed", values, ...undo });
}

/** Into a ZIP file beside what is selected, without a question. */
export async function compress(): Promise<void> {
  const what = chosen();
  if (!what) return;
  const archive = childPath(what.folder, `${what.name}.zip`);
  await pack(what.items, { archive, level: "normal", password: null });
}

export async function compressAs(): Promise<void> {
  const what = chosen();
  if (!what) return;
  let wanted: Wanted | null = null;
  const confirm = (answer: Wanted) => {
    wanted = answer;
  };
  const yes = await ask((asking) => (
    <CompressDialog asking={asking} {...what} onConfirm={confirm} />
  ));
  if (yes && wanted) await pack(what.items, wanted);
}

function selectedArchives(): Archive[] {
  const refs = selectedRefs();
  return selectedEntries().flatMap(({ name, path }, i) => {
    const item = refs[i];
    return item ? [{ item, name, path }] : [];
  });
}

/** Each archive for itself: into a new folder, when it would leave several items lying about. */
export async function extractHere(): Promise<void> {
  const target = openedFolder()?.path;
  if (!target) return;
  const archives = selectedArchives();
  const several = await Promise.all(archives.map(leavesSeveral));
  const all: Extracted = { created: [], done: [], isIncomplete: false };
  for (const ownFolder of [true, false]) {
    const those = archives.filter((_, i) => several[i] === ownFolder);
    if (those.length === 0) continue;
    const part = await extract(those, { target, ownFolder, onConflict: "keepBoth" });
    all.created.push(...part.created);
    all.done.push(...part.done);
    all.isIncomplete ||= part.isIncomplete;
  }
  const [folder] = all.created;
  showExtracted(all, archives.length === 1 && several[0] && folder ? folder : target);
}

async function leavesSeveral({ item }: Archive): Promise<boolean> {
  const preview = await call("media.preview", { item }).catch(() => null);
  if (preview?.kind !== "archive" || preview.truncated) return true;
  return hasSeveralAtTop(preview.entries.map(({ path }) => path));
}

function showExtracted({ created, done, isIncomplete }: Extracted, target: string): void {
  selectCreated({ created });
  const [first] = done;
  if (!first || isIncomplete) return;
  const values = { folder: nameOf(target) || target };
  // One press undoes everything or is not offered.
  const undo = done.length === 1 && undoOf(first);
  showNotice({ kind: "success", text: "operations.archive.extracted", values, ...undo });
}

export async function extractTo(): Promise<void> {
  const folder = openedFolder()?.path;
  const [archive] = selectedArchives();
  if (!folder || !archive) return;
  const place = placeOf(activeTab());
  let destination = null as Destination | null;
  const target = childPath(folder, unpackedName(archive.name));
  const yes = await ask((asking) => (
    <ExtractDialog
      asking={asking}
      archive={archive}
      folder={folder}
      target={target}
      onConfirm={(answer) => {
        destination = answer;
      }}
    />
  ));
  if (!yes || !destination) return;
  const how = { target: destination.target, ownFolder: false, onConflict: null };
  const extracted = await extract([archive], how);
  showExtracted(extracted, destination.target);
  if (!destination.openWhenDone || extracted.done.length === 0) return;
  const there = { kind: "folder", path: destination.target } as const;
  // Whoever has gone on to something else keeps it.
  if (placeOf(activeTab()) === place) navigate.to(there);
  else navigate.openTab(there);
}
