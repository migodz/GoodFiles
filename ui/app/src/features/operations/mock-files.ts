// Lets the sample folder change with the operations of the interface.
import type { FileKind, ItemRef, Operation } from "@goodfiles/contracts";
import type { MockHost } from "../../core/mock";
import { now } from "../../core/params";
import { putIn, showChanges, takeOut } from "../folder/mock";
import { childPath } from "../folder/path";
import { useFolder } from "../folder/store";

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
    case "copy":
    case "move":
      return copies(operation.items, operation.target);
    default:
      return [];
  }
}

const REMOVES = new Set<Operation["kind"]>(["recycle", "move", "createFolder"]);

export function changeFiles(operation: Operation, host: MockHost) {
  const gone = REMOVES.has(operation.kind) && "items" in operation ? operation.items : [];
  const removed = gone
    .map((item) => typeof item !== "string" && takeOut(item))
    .filter((name) => typeof name === "string");
  const created = made(operation);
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

/** Opens a menu as the right mouse button does, for the pictures of `states.ts`. */
export function openSampleMenu(state: string | null): void {
  if (state !== "context-menu" && state !== "folder-menu") return;
  const stop = useFolder.subscribe(({ listing }) => {
    const rows = listing?.complete ? listing.rows : 0;
    if (rows === 0) return;
    stop();
    setTimeout(() => {
      const target =
        state === "context-menu"
          ? document.getElementById("folder-row-9")
          : document.querySelector("h1");
      const [clientX, clientY] = [470, 264];
      target?.dispatchEvent(
        new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          button: 2,
          clientX,
          clientY,
        }),
      );
    }, 100);
  });
}
