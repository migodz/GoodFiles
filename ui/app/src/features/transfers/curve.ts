import { CURVE_STEPS } from "../operations/progress";

/** Room above the highest point. */
const TOP = 0.22;

/**
 * The line of the speed as points from 0 to 1 in both directions, 0 at the left and at the top.
 * It ends at `fraction`. Parts that were not seen take the speed of the next one that was.
 */
export function curvePoints(
  curve: readonly (number | undefined)[],
  fraction: number,
): readonly (readonly [x: number, y: number])[] {
  const first = curve.find((speed) => speed !== undefined);
  if (first === undefined) return [];
  const highest = Math.max(...curve.map((speed) => speed ?? 0));
  const height = (speed: number) => 1 - (speed / highest) * (1 - TOP);
  const points: [number, number][] = [];
  let next = first;
  // From the right, so that a gap finds the speed that follows it.
  for (let i = curve.length - 1; i >= 0; i--) {
    next = curve[i] ?? (points.length > 0 ? next : first);
    points.unshift([Math.min((i + 0.5) / CURVE_STEPS, fraction), height(next)]);
  }
  const end = points.at(-1)?.[1] ?? 1;
  // The first one stands at the edge, so that the line does not begin with a level piece.
  const [earliest, ...others] = points;
  return [[0, earliest?.[1] ?? 1], ...others, [fraction, end]];
}
