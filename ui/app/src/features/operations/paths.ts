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

export interface Step {
  label: string;
  path: string;
}

/** The steps of a path as people know them: a drive by its own name, then the folders. */
export function stepsTo(path: string, locations: readonly Location[]): Step[] {
  const location = locationOf(path, locations);
  const share = /^\\\\[^\\]+\\[^\\]+/.exec(path)?.[0];
  const root = location?.path ?? share ?? parts(path)[0] ?? path;
  const steps = [{ label: location?.label ?? root, path: root }];
  for (const label of parts(path.slice(root.length))) {
    const parent = steps.at(-1)?.path.replace(/\\$/, "");
    steps.push({ label, path: `${parent}\\${label}` });
  }
  return steps;
}

export const pathSteps = (path: string, locations: readonly Location[]): string[] =>
  stepsTo(path, locations).map(({ label }) => label);

/** Keeps the first step and the last two. */
export const shortSteps = (steps: readonly string[]): readonly string[] =>
  steps.length > 4 ? [steps[0] ?? "", "…", ...steps.slice(-2)] : steps;

/** The last two folders, as a list has room for. The drive only when there is nothing else. */
export const lastSteps = (steps: readonly string[]): readonly string[] =>
  steps.length > 1 ? steps.slice(1).slice(-2) : steps;
