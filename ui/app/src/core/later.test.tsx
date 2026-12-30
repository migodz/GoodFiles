import type { Icon } from "@phosphor-icons/react";
import { renderToString } from "react-dom/server";
import { beforeEach, expect, test, vi } from "vitest";
import { defineFeature, installFeatures } from "./feature";
import { later, laterRun, readAhead } from "./later";

const Hello = ({ name }: { name: string }) => <p>{name}</p>;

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
  const run = vi.fn((fails: boolean) => {
    if (fails) throw new Error("no");
  });
  const command = laterRun(async () => run);
  await readAll();
  const done = command(false);
  expect(run).toHaveBeenCalledTimes(1);
  await done;
  await expect(command(true)).rejects.toThrow("no");
});

test("icons of commands are read ahead", async () => {
  const command = { id: "test.go", run: () => undefined };
  const Go = (() => null) as unknown as Icon;
  installFeatures([
    defineFeature({ id: "test", commands: [command], icons: async () => ({ "test.go": Go }) }),
  ]);
  await readAll();
  expect(command).toMatchObject({ icon: Go });
});
