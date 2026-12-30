import type { Breadcrumb } from "@goodfiles/contracts";

/** Steps of a path before the host has answered, and when it cannot. */
export function breadcrumbsOf(path: string): Breadcrumb[] {
  // A network share is one step: `\\server\share`.
  const [root = path, rest = ""] =
    /^(\\\\[^\\]+\\[^\\]+)\\?(.*)$/.exec(path)?.slice(1) ??
    /^([A-Za-z]:)\\?(.*)$/.exec(path)?.slice(1) ??
    [];
  const crumbs = [{ label: root, path: /^[A-Za-z]:$/.test(root) ? `${root}\\` : root }];
  for (const label of rest.split("\\").filter(Boolean)) {
    crumbs.push({ label, path: childPath(crumbs.at(-1)?.path ?? root, label) });
  }
  return crumbs;
}

export const childPath = (folder: string, name: string): string =>
  `${folder.replace(/\\$/, "")}\\${name}`;
