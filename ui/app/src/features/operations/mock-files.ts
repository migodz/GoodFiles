// Lets the sample folder change with the operations of the interface.
import type { FileKind, ItemRef, Operation, OperationSummary } from "@goodfiles/contracts";
import type { MockHost } from "../../core/mock";
import { now } from "../../core/params";
import { useSettings } from "../../core/settings";
import { entryOf, putIn, rename, showChanges, takeOut } from "../folder/mock";
import { childPath } from "../folder/path";
import { select, useFolder } from "../folder/store";
import { compressAs, extractHere, extractTo } from "./archive/actions";
import { deletePermanently, recycle } from "./deletion";
import { startRename, typeName } from "./naming/store";
import { unpackedName } from "./new-names";
import { type Chosen, chosen } from "./selected";

const KINDS: Record<string, FileKind> = { txt: "text", md: "text", zip: "archive", png: "image" };
const nameOf = (path: string) => path.slice(path.lastIndexOf("\\") + 1);

/** What is made in the folder on screen, with its path. */
function made(operation: Operation): { path: string; kind: FileKind }[] {
  const file = (path: string) => ({ path, kind: KINDS[path.split(".").at(-1) ?? ""] ?? "other" });
  const copies = (items: readonly ItemRef[], folder: string) =>
    items.flatMap((item) =>
      item.kind === "path" ? [file(childPath(folder, nameOf(item.path)))] : [],
    );
  switch (operation.kind) {
    case "createFolder":
      return [{ path: childPath(operation.parent, operation.name), kind: "folder" }];
    case "createFile":
      return [file(childPath(operation.parent, operation.name))];
    case "createFromClipboard":
      return [file(childPath(operation.parent, "剪贴板图片.png"))];
    case "compress":
      return [file(operation.archive)];
    case "extract":
      if (!operation.ownFolder) return [{ path: operation.target, kind: "folder" }];
      return operation.archives.flatMap((item) => {
        const name = item.kind === "path" ? nameOf(item.path) : entryOf(item)?.name;
        if (!name) return [];
        return [{ path: childPath(operation.target, unpackedName(name)), kind: "folder" as const }];
      });
    case "copy":
    case "move":
      return copies(operation.items, operation.target);
    default:
      return [];
  }
}

const REMOVES = new Set<Operation["kind"]>([
  "recycle",
  "deletePermanently",
  "move",
  "createFolder",
]);

/** How the host names an operation. */
export function summaryOf(
  operation: Operation,
): Pick<OperationSummary, "sample" | "chosenItems" | "sampleKind"> {
  if ("name" in operation && operation.name) {
    return { sample: operation.name, chosenItems: 1, sampleKind: null };
  }
  const items: readonly (ItemRef | string)[] = "items" in operation ? operation.items : [];
  const [first] = items;
  const path = typeof first === "string" ? first : first?.kind === "path" ? first.path : null;
  const entry = first && typeof first !== "string" ? entryOf(first) : null;
  const sample = entry?.name ?? (path === null ? null : nameOf(path));
  return { sample, chosenItems: items.length, sampleKind: entry?.kind ?? null };
}

/** The new names that an operation gives. */
function renamed(operation: Operation): { item: ItemRef; newName: string }[] {
  if (operation.kind === "rename") return operation.changes;
  if (operation.kind !== "setAttributes" || !operation.newName) return [];
  const { newName } = operation;
  return operation.items.map((item) => ({ item, newName }));
}

export function changeFiles(operation: Operation, host: MockHost) {
  const { path: folder } = useFolder.getState();
  const moved = renamed(operation).flatMap(({ item, newName }) => {
    const name = rename(item, newName);
    return name && folder
      ? [{ from: childPath(folder, name), to: childPath(folder, newName) }]
      : [];
  });
  if (moved.length > 0) {
    showChanges(host);
    return { moved };
  }
  const gone = REMOVES.has(operation.kind) && "items" in operation ? operation.items : [];
  const removed = gone
    .map((item) => typeof item !== "string" && takeOut(item))
    .filter((name) => typeof name === "string");
  const created = made(operation).filter(isInFolder(folder));
  for (const { path, kind } of created) {
    putIn({
      name: nameOf(path),
      kind,
      modifiedMs: now().getTime(),
      ...(kind !== "folder" && { size: 0 }),
    });
  }
  if (removed.length === 0 && created.length === 0) return undefined;
  showChanges(host);
  return { created: created.map(({ path }) => path), removed };
}

/** Only what is directly in the folder on screen. */
const isInFolder = (folder: string | null) => (each: { path: string }) =>
  folder !== null && each.path === childPath(folder, nameOf(each.path));

/** Opens a menu or a question, for the pictures of `states.ts`. */
export function openSampleMenu(state: string | null): void {
  const show = SHOWS[state ?? ""];
  if (!show) return;
  const stop = useFolder.subscribe(({ listing }) => {
    if (!listing?.complete || listing.rows === 0) return;
    stop();
    setTimeout(show, 100);
  });
}

/** As the right mouse button does. */
const openMenuAt = (selector: string) => () =>
  document.querySelector(selector)?.dispatchEvent(
    new MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      button: 2,
      clientX: 470,
      clientY: 264,
    }),
  );

const selectAnd = (first: number, last: number, run: (of: Chosen) => Promise<void>) => () => {
  select(first);
  select(last, "range");
  void run(chosen());
};

const selectNamed = (name: string, run: (of: Chosen) => Promise<void>) => () => {
  const { listing } = useFolder.getState();
  const [id] = listing?.find(new Set([name])) ?? [];
  if (!listing || id === undefined) return;
  select(listing.rowOf(id));
  void run(chosen());
};

const SHOWS: Record<string, () => void> = {
  "context-menu": openMenuAt("#folder-row-9"),
  "folder-menu": openMenuAt("h1"),
  delete: selectAnd(9, 11, deletePermanently),
  "delete-many": selectAnd(1, 12, deletePermanently),
  compress: selectAnd(9, 11, compressAs),
  extract: selectNamed("印刷素材.zip", extractTo),
  password: selectNamed("印刷素材.zip", extractHere),
  denied: selectAnd(9, 9, recycle),
  naming: selectNamed("图片清单.json", async () => startRename()),
  "naming-problem": selectNamed("图片清单.json", async () => {
    startRename();
    typeName("封面备选.png");
  }),
  "verify-copies": () => useSettings.setState({ "settings.verifyCopies": true }),
  "confirm-recycle": () => {
    useSettings.setState({ "operations.confirmRecycle": true });
    selectAnd(9, 11, recycle)();
  },
};
