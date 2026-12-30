import type { Location } from "@goodfiles/contracts";
import { locationOf } from "../../core/locations";

const parts = (path: string) => path.split("\\").filter(Boolean);

/** Folder that contains an item; the path itself for the root of a drive. */
export const parentPath = (path: string): string => {
  const end = path.replace(/\\+$/, "").lastIndexOf("\\");
  if (end <= 1) return path;
  const parent = path.slice(0, end);
  return /^[A-Za-z]:$/.test(parent) ? `${parent}\\` : parent;
};

/** The steps of a path as people know them: a drive by its own name, then the folders. */
export function pathSteps(path: string, locations: readonly Location[]): string[] {
  const location = locationOf(path, locations);
  if (location) return [location.label, ...parts(path.slice(location.path.length))];
  const share = /^\\\\[^\\]+\\[^\\]+/.exec(path)?.[0];
  return share ? [share, ...parts(path.slice(share.length))] : parts(path);
}

/** Keeps the first step and the last two. */
export const shortSteps = (steps: readonly string[]): readonly string[] =>
  steps.length > 4 ? [steps[0] ?? "", "…", ...steps.slice(-2)] : steps;
