import type { FileKind, RenameChange } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { startParams } from "../../core/params";
import { samplePictures } from "../operations/mock-pictures";
import { openBatchRename } from "./batch-rename";
import type { RuleSpec } from "./rules";
import type { RenameItem } from "./session";

const FOLDER = "D:\\工作\\秋季画册项目\\样片";
const taken = (day: number) => new Date(2026, 9, day, 10, 20).getTime();

const pictures: [name: string, day: number, sample: string][] = [
  ["IMG_4021.jpg", 18, "fjord"],
  ["IMG_4022.jpg", 18, "lake"],
  ["IMG_4037.jpg", 18, "bridge"],
  ["IMG_4052.jpg", 19, "road"],
  ["IMG_4066.jpg", 20, "beam"],
  ["IMG_4071.jpg", 20, "mist"],
  ["DSC00318.JPG", 21, "peak"],
  ["DSC00325.JPG", 22, "dawn"],
  ["微信图片_20261022.jpg", 22, "boats"],
  ["未命名 2.jpg", 22, "sunset"],
];

const itemOf = (name: string, kind: FileKind, day: number): RenameItem => {
  const path = `${FOLDER}\\${name}`;
  return {
    item: { kind: "path", path },
    path,
    name,
    kind,
    modifiedMs: taken(day),
    takenMs: kind === "image" ? taken(day) : null,
  };
};

const items = pictures.map(([name, day]) => itemOf(name, "image", day));
const count = startParams.rows;
const many = Array.from({ length: count }, (_, i) => {
  const [name, day] = pictures[i % pictures.length] ?? ["", 1];
  return itemOf(name.replace(".", ` ${i}.`), "image", day);
});

const RULES: Record<string, readonly RuleSpec[] | undefined> = {
  rename: [
    { kind: "replace", find: "IMG_", replacement: "样片_" },
    { kind: "date", format: "20261018", at: "start" },
    { kind: "case", part: "extension", to: "lower" },
  ],
  "rename-slow": [{ kind: "text", text: "新", at: "start" }],
  "rename-unchecked": [{ kind: "text", text: "新", at: "start" }],
  renameproblems: [
    { kind: "remove", at: "end", count: 1 },
    { kind: "replace", find: "微信", replacement: "微信:" },
  ],
  renameoptions: [
    { kind: "remove", at: "start", count: 4 },
    { kind: "number", start: 1, digits: 3, at: "start" },
    { kind: "text", text: "秋季_", at: "start" },
  ],
  renamenew: [{ kind: "replace", find: "", replacement: "" }],
};

const rules = RULES[startParams.state ?? ""];
if (rules) {
  // Once the folder is open.
  const stop = useNavigation.subscribe(() => {
    if (placeOf(activeTab()).kind !== "folder") return;
    stop();
    setTimeout(() => openBatchRename(count > 0 ? many : items, rules));
  });
}

/** Names in the folder that are not in the list. */
const others = new Set(["IMG_402.jpg"]);

let hasFailed = false;
function problemsOf(changes: readonly RenameChange[]) {
  const names = changes.map(({ newName }) => newName.toLowerCase());
  const uses = new Map<string, number>();
  for (const name of names) uses.set(name, (uses.get(name) ?? 0) + 1);
  return names.map((name) =>
    (uses.get(name) ?? 0) > 1 || others.has(name) ? { code: "alreadyExists" as const } : null,
  );
}

for (const [name, , sample] of pictures) samplePictures.push([name.slice(0, 8), sample]);

export default {
  /** Fails once in the state `rename-unchecked`. */
  "ops.checkRename": ({ changes }) => {
    if (startParams.state === "rename-unchecked" && !hasFailed) {
      hasFailed = true;
      throw new HostError({ code: "internal" });
    }
    return { problems: problemsOf(changes) };
  },
} satisfies MockHandlers;
