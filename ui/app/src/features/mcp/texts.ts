import type { McpApproval } from "@goodfiles/contracts";
import { foldPath } from "../settings/paths";

/** Message of the title, which names the application as `app`, and what it counts. */
export function titleOf({ plan }: McpApproval): { text: string; count?: number } {
  if (!plan) return { text: "mcp.requestConnectTitle" };
  const of = (kind: string) => plan.changes.filter(({ change }) => change.kind === kind).length;
  const [moves, renames] = [of("move"), of("rename")];
  if (moves > 0) return { text: "mcp.requestMoveTitle", count: moves };
  if (renames > 0) return { text: "mcp.requestRenameTitle", count: renames };
  return { text: "mcp.requestCreateTitle", count: of("createFolder") };
}

const WIDE = /[\u1100-\u11ff\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60]/;
/** Chinese characters are twice as wide as others. */
export const widthOf = (text: string): number =>
  [...text].reduce((width, char) => width + (WIDE.test(char) ? 2 : 1), 0);
const NAME_WIDTH = 40;

/** A notice has two lines. The name that an application gives itself must not take both. */
export function shortName(name: string): string {
  let width = 0;
  let kept = "";
  for (const char of name) {
    width += widthOf(char);
    if (width < NAME_WIDTH) kept += char;
  }
  return width > NAME_WIDTH ? `${kept.trimEnd()}…` : name;
}

/** The whole path, and then with less and less of its middle. Its ends always stay. */
export function pathForms(path: string): string[] {
  const forms = [path];
  for (let names = path.split("\\").length; names > 0; names -= 1) {
    const form = foldPath(path, names);
    if (form !== forms.at(-1)) forms.push(form);
  }
  return forms;
}

/** Characters before the extension that stay as well. Numbers often stand there. */
const KEPT = 2;

/** The beginning, which can be cut, the characters that stay, and the extension. */
export function nameParts(name: string, isFolder: boolean): [string, string, string] {
  const dot = isFolder ? -1 : name.lastIndexOf(".");
  const stem = [...(dot > 0 ? name.slice(0, dot) : name)];
  return [
    stem.slice(0, -KEPT).join(""),
    stem.slice(-KEPT).join(""),
    dot > 0 ? name.slice(dot) : "",
  ];
}
