import type { Icon, IconProps } from "@phosphor-icons/react";
import { forwardRef } from "react";
import { renderToString } from "react-dom/server";
import { beforeEach, expect, test, vi } from "vitest";
import { later, laterIcons, laterRun, readAhead } from "./later";

const Hello = ({ name }: { name: string }) => <p>{name}</p>;

const Go: Icon = forwardRef<SVGSVGElement, IconProps>(({ size }, ref) => (
  <svg ref={ref} width={size} data-go />
));

/** Lets one quiet moment after the other pass until all is read, and counts what was read. */
async function readAll() {
  const moments: (() => void)[] = [];
  readAhead((then) => moments.push(then));
  let count = 0;
  for (let moment = moments.shift(); moment; moment = moments.shift()) {
    moment();
    count++;
    await new Promise((resolve) => setTimeout(resolve));
  }
  return count - 1;
}

beforeEach(async () => {
  await readAll();
});

test("a part that was read ahead appears at once, and is not read again", async () => {
  const load = vi.fn(async () => Hello);
  const Part = later(load);
  expect(load).not.toHaveBeenCalled();
  expect(renderToString(<Part name="you" />)).toBe("");
  expect(await readAll()).toBe(1);
  expect(renderToString(<Part name="you" />)).toBe("<p>you</p>");
  expect(await readAll()).toBe(0);
  expect(load).toHaveBeenCalledTimes(1);
});

test("parts are read one after the other, also those that they bring along", async () => {
  const inner = vi.fn(async () => Hello);
  later(async () => {
    later(inner);
    return Hello;
  });
  expect(await readAll()).toBe(2);
  expect(inner).toHaveBeenCalledTimes(1);
});

test("a part that cannot be read does not stop the others", async () => {
  later<{ name: string }>(() => Promise.reject(new Error("gone")));
  const Part = later(async () => Hello);
  expect(await readAll()).toBe(2);
  expect(renderToString(<Part name="you" />)).toBe("<p>you</p>");
});

test("a part that is added after all were read is read as well", async () => {
  const moments: (() => void)[] = [];
  readAhead((then) => moments.push(then));
  moments.shift()?.();
  expect(moments).toHaveLength(0);
  const load = vi.fn(async () => Hello);
  later(load);
  expect(moments).toHaveLength(1);
  moments.shift()?.();
  expect(load).toHaveBeenCalledTimes(1);
});

test("what was read ahead runs within the call, and its failure is passed on", async () => {
  const run = vi.fn((target: string) => {
    if (target === "b") throw new Error("no");
  });
  let selected = "a";
  const command = laterRun(
    async () => run,
    () => selected,
  );
  await readAll();
  const done = command();
  expect(run.mock.calls).toEqual([["a"]]);
  await done;
  selected = "b";
  await expect(command()).rejects.toThrow("no");
});

test("an icon keeps its place until it is read", async () => {
  const GoLater = laterIcons(async () => ({ Go }))("Go");
  expect(renderToString(<GoLater size={18} className="x" />)).toBe(
    '<svg width="18" height="18" class="x" aria-hidden="true"></svg>',
  );
  await readAll();
  expect(renderToString(<GoLater size={18} />)).toBe('<svg width="18" data-go="true"></svg>');
});
