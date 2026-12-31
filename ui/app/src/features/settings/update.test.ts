import type { Commands, ErrorCode, UpdateStatus } from "@goodfiles/contracts";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { useNotices } from "../../core/notice";
import {
  channelChanged,
  checkForUpdate,
  downloadUpdate,
  readUpdateStatus,
  restart,
  restartWhenDone,
  stopWaiting,
  useUpdate,
} from "./update";

type Answer = { result: unknown } | { error: { code: ErrorCode } };
let receive: Parameters<Transport["start"]>[0];
let asked: string[] = [];
let answers: Partial<Record<keyof Commands, () => Answer>> = {};

const says = (result: unknown) => () => ({ result });
const fails = (code: ErrorCode) => () => ({ error: { code } });
const emit = (event: string, data: unknown) => receive.message({ event, data });
const becomes = (status: UpdateStatus) => emit("app.updateStatusChanged", status);
const tasks = (...states: string[]) => says({ items: states.map((state) => ({ state })) });
const settled = () => vi.advanceTimersByTimeAsync(0);
const state = () => useUpdate.getState().status?.state;
const times = (method: string) => asked.filter((each) => each === method).length;
const ready: UpdateStatus = { state: "ready", version: "2.0.0" };

beforeEach(() => {
  vi.useFakeTimers();
  asked = [];
  answers = { "ops.list": tasks(), "app.installUpdate": says({}) };
  connect({
    start: (to) => {
      receive = to;
    },
    send: ({ id, method }) => {
      asked.push(method);
      const answer = answers[method as keyof Commands] ?? fails("unavailable");
      queueMicrotask(() => receive.message({ id, ...answer() }));
    },
  });
  useNotices.setState({ notices: [] });
});
afterEach(() => {
  stopWaiting();
  vi.useRealTimers();
});

test("an event that overtakes the answer counts", async () => {
  becomes({ state: "idle" });
  answers["app.checkForUpdate"] = () => {
    becomes({ state: "checking" });
    return { result: { state: "idle" } };
  };
  await checkForUpdate();
  expect(state()).toBe("checking");
  // Without one, the answer does.
  answers["app.checkForUpdate"] = says({ state: "latest", checkedMs: 1 });
  await checkForUpdate();
  expect(state()).toBe("latest");
});

test("says that there are no updates in a host without them, until it hears of one", async () => {
  await readUpdateStatus();
  expect(useUpdate.getState().unavailable).toBe(true);
  await channelChanged();
  expect(times("app.checkForUpdate")).toBe(0);
  becomes({ state: "idle" });
  expect(useUpdate.getState().unavailable).toBe(false);
});

test("a check that the host does not have is not a failure of the network", async () => {
  becomes({ state: "idle" });
  await checkForUpdate();
  expect(useUpdate.getState()).toMatchObject({ status: null, unavailable: true });
});

test("a request that is refused looks like one that failed", async () => {
  answers["app.checkForUpdate"] = fails("network");
  await checkForUpdate();
  expect(state()).toBe("checkFailed");
  answers["app.downloadUpdate"] = fails("diskFull");
  await downloadUpdate("2.0.0");
  expect(useUpdate.getState().status).toEqual({ state: "installFailed", version: "2.0.0" });
});

test("another channel is checked at once, or after what is going on", async () => {
  answers["app.checkForUpdate"] = says({ state: "checking" });
  becomes({ state: "idle" });
  await channelChanged();
  expect(times("app.checkForUpdate")).toBe(1);
  becomes({ state: "downloading", version: "2.0.0", percent: 10 });
  await channelChanged();
  becomes({ state: "downloading", version: "2.0.0", percent: 90 });
  expect(times("app.checkForUpdate")).toBe(1);
  becomes(ready);
  expect(times("app.checkForUpdate")).toBe(2);
  // Only once.
  await settled();
  becomes(ready);
  expect(times("app.checkForUpdate")).toBe(2);
});

test("counts paused and waiting transfers, and does not restart over them", async () => {
  becomes(ready);
  answers["ops.list"] = tasks("done", "paused", "needsDecision", "failed", "queued");
  expect(await restart()).toBe(3);
  expect(times("app.installUpdate")).toBe(0);
  answers["ops.list"] = tasks("done", "cancelled", "partial");
  expect(await restart()).toBe(0);
  expect(times("app.installUpdate")).toBe(1);
});

test("a transfer that began just now is counted as well", async () => {
  becomes(ready);
  answers["app.installUpdate"] = fails("inUse");
  expect(await restart()).toBe(1);
  expect(useNotices.getState().notices).toEqual([]);
});

test("a restart that fails says so", async () => {
  becomes(ready);
  answers["app.installUpdate"] = fails("notFound");
  expect(await restart()).toBe(0);
  expect(useNotices.getState().notices[0]?.text).toBe("settings.about.installFailed");
  expect(useUpdate.getState().restarting).toBe(false);
});

test("restarts after the last transfer", async () => {
  becomes(ready);
  answers["ops.list"] = tasks("running", "paused");
  await restartWhenDone();
  answers["ops.list"] = tasks("done", "paused");
  emit("ops.statusChanged", { state: "done" });
  await settled();
  expect(times("app.installUpdate")).toBe(0);
  expect(useUpdate.getState().waiting).toBe(true);
  answers["ops.list"] = tasks("done", "cancelled");
  emit("ops.statusChanged", { state: "cancelled" });
  await settled();
  expect(times("app.installUpdate")).toBe(1);
});

test("tries again when the host still sees a transfer", async () => {
  becomes(ready);
  answers["app.installUpdate"] = fails("inUse");
  await restartWhenDone();
  answers["app.installUpdate"] = says({});
  await vi.advanceTimersByTimeAsync(1000);
  expect(times("app.installUpdate")).toBe(2);
  expect(useUpdate.getState().waiting).toBe(false);
});

test("two transfers that end together are both noticed", async () => {
  becomes(ready);
  answers["ops.list"] = tasks("running", "running");
  await restartWhenDone();
  answers["ops.list"] = tasks("done", "running");
  emit("ops.statusChanged", { state: "done" });
  // While they are counted.
  emit("ops.statusChanged", { state: "done" });
  await settled();
  answers["ops.list"] = tasks("done", "done");
  await vi.advanceTimersByTimeAsync(1000);
  expect(times("app.installUpdate")).toBe(1);
});

test("does not restart after it was called off, or without an update", async () => {
  for (const callOff of [stopWaiting, () => becomes({ state: "latest", checkedMs: 1 })]) {
    becomes(ready);
    answers["ops.list"] = tasks("running");
    await restartWhenDone();
    answers["ops.list"] = tasks("done");
    // Also when it is just being tried.
    emit("ops.statusChanged", { state: "done" });
    callOff();
    emit("ops.statusChanged", { state: "done" });
    await vi.advanceTimersByTimeAsync(5000);
    expect(times("app.installUpdate")).toBe(0);
    expect(useUpdate.getState().waiting).toBe(false);
  }
});
