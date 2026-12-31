import type { AiStatus } from "@goodfiles/contracts";
import { beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { readAiStatus, useAi } from "./status";

let requests: { id: number; method: string }[];
let receive: Parameters<Transport["start"]>[0];
const status = (bytes: number): AiStatus => ({
  enabled: true,
  place: "local",
  local: { state: "installed", bytes },
  cloud: null,
  providers: [],
});

beforeEach(() => {
  requests = [];
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request),
  });
  useAi.setState({ status: null, unavailable: false });
});

test("an answer does not replace news that came after the question", async () => {
  const read = readAiStatus();
  receive.message({ event: "ai.statusChanged", data: status(2) });
  receive.message({ id: requests[0]?.id, result: status(1) });
  await read;
  expect(useAi.getState().status).toEqual(status(2));
});

test("without an answer it says why, until one comes", async () => {
  const failed = readAiStatus();
  receive.message({ id: requests[0]?.id, error: { code: "internal" } });
  await failed;
  expect(useAi.getState()).toEqual({ status: null, unavailable: "error.internal" });
  const read = readAiStatus();
  receive.message({ id: requests[1]?.id, result: status(1) });
  await read;
  expect(useAi.getState()).toEqual({ status: status(1), unavailable: false });
});

test("what is known stays when it cannot be read again", async () => {
  useAi.setState({ status: status(1) });
  const read = readAiStatus();
  receive.message({ id: requests[0]?.id, error: { code: "internal" } });
  await read;
  expect(useAi.getState()).toEqual({ status: status(1), unavailable: false });
});
