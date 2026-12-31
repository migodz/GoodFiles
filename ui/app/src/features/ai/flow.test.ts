// The whole way of a request and of a change of the cloud model, with a host that the tests play.
import type { AiRequest, AiStatus, ErrorCode } from "@goodfiles/contracts";
import { beforeAll, beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { installFeatures } from "../../core/feature";
import { useNotices } from "../../core/notice";
import { loadSettings, useSettings } from "../../core/settings";
import { type About, type AiSession, type Answer, openAiSession } from "./ask";
import { removeCloud, saveCloud } from "./cloud";
import { type Decision, useDialogs } from "./dialogs";
import feature from "./index";
import { receiveAiStatus, useAi } from "./status";

const cloud = {
  provider: "sample",
  providerName: "Sample Cloud",
  baseUrl: "https://api.example.com/v1",
  model: "sample-large",
};
const local: AiStatus = {
  enabled: true,
  place: "local",
  local: { state: "installed", bytes: 1 },
  cloud,
  providers: [{ id: "sample", name: "Sample Cloud", baseUrl: cloud.baseUrl, models: [] }],
};
const remote: AiStatus = { ...local, place: "cloud" };
const elsewhere: AiStatus = {
  ...remote,
  cloud: { ...cloud, baseUrl: "https://relay.example.net/v1" },
};

type Reply = { result: unknown } | { error: { code: ErrorCode } };
let requests: { id: number; method: string; params: unknown }[];
let receive: Parameters<Transport["start"]>[0];
const settled = async () => {
  for (let turn = 0; turn < 5; turn += 1) await new Promise((resolve) => setTimeout(resolve));
};
/** Answers the oldest request, which has to be this one. */
async function reply(method: string, answer: Reply): Promise<unknown> {
  await settled();
  const request = requests.shift();
  expect(request?.method).toBe(method);
  receive.message({ id: request?.id, ...answer });
  await settled();
  return request?.params;
}
const accept = (task = 1) => reply("ai.ask", { result: { task } });
const fail = (code: ErrorCode) => reply("ai.ask", { error: { code } });
const notices = () => useNotices.getState().notices.map(({ text }) => text);
const asked = () => useDialogs.getState().questions.map(({ title }) => title.text);
async function decide(decision: Decision): Promise<void> {
  await settled();
  useDialogs.getState().questions[0]?.answer(decision);
  await settled();
}

async function start(status: AiStatus | null, values: Record<string, unknown> = {}) {
  requests = [];
  installFeatures([feature]);
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request),
  });
  const loaded = loadSettings();
  receive.message({ id: requests.shift()?.id, result: { values } });
  await loaded;
  useAi.setState({ status });
}

// Reading it takes longer than the tests wait.
beforeAll(() => import("./consent-dialog"));

let session: AiSession;
beforeEach(() => {
  session = openAiSession();
  useNotices.setState({ notices: [] });
  useDialogs.setState({ questions: [], setup: null });
});

const summary = (path = "a"): AiRequest => ({ kind: "summarise", item: { kind: "path", path } });
/** Keeps the answer, which comes while the test goes on. */
function ask(request = summary(), about: About = { items: { files: 1 } }) {
  const kept: { answer: Answer | null } = { answer: null };
  void session.ask(request, about).then((answer) => {
    kept.answer = answer;
  });
  return kept;
}

test("what is allowed is sent without a question, with the service that was seen", async () => {
  await start(remote, { "ai.readContents": "allow" });
  const kept = ask();
  expect(await accept(7)).toMatchObject({ allowed: [], service: cloud.baseUrl });
  expect(kept.answer).toEqual({ kind: "started", task: 7 });
  expect(asked()).toEqual([]);
});

test("nothing is sent before the answer, and nothing at all after no", async () => {
  await start(local);
  const kept = ask();
  await settled();
  expect(asked()).toEqual(["ai.consent.contents"]);
  expect(requests).toEqual([]);
  await decide("deny");
  expect(kept.answer).toEqual({ kind: "refused" });
  expect(requests).toEqual([]);
});

test("once is for the same items, always is stored after the host has accepted", async () => {
  await start(local);
  ask();
  await decide("once");
  expect(await accept()).toMatchObject({ allowed: ["contents"], service: null });
  ask();
  expect(await accept()).toMatchObject({ allowed: ["contents"] });
  // Another file.
  ask(summary("b"));
  await decide("always");
  expect(requests.map(({ method }) => method)).toEqual(["ai.ask"]);
  await accept();
  expect(await reply("settings.set", { result: {} })).toEqual({
    values: { "ai.readContents": "allow" },
  });
});

test("always is not stored for a request that the host refuses", async () => {
  await start(local);
  const kept = ask();
  await decide("always");
  await fail("excluded");
  expect(kept.answer).toMatchObject({ kind: "problem", problem: { text: "ai.problem.excluded" } });
  expect(requests).toEqual([]);
});

test("always is not stored when another service was chosen meanwhile", async () => {
  await start(local);
  const kept = ask();
  await decide("always");
  receiveAiStatus(remote);
  await accept();
  expect(kept.answer?.kind).toBe("started");
  expect(requests).toEqual([]);
  expect(useSettings.getState()["ai.readContents"]).toBe("ask");
});

test("what was allowed once ends with the page", async () => {
  await start(local);
  ask();
  await decide("once");
  await accept();
  session.close();
  ask();
  await settled();
  expect(asked()).toEqual(["ai.consent.contents"]);
});

test("what was allowed once does not count for another service", async () => {
  await start(local);
  ask();
  await decide("once");
  await accept();
  receiveAiStatus(remote);
  ask();
  await settled();
  expect(asked()).toEqual(["ai.consent.contents"]);
  await decide("once");
  await accept();
  receiveAiStatus(elsewhere);
  ask();
  await settled();
  expect(asked()).toEqual(["ai.consent.contents"]);
});

test("after a change of the model everything is asked, also what is allowed", async () => {
  await start(local, { "ai.readContents": "allow" });
  const kept = ask();
  await fail("modelChanged");
  await reply("ai.status", { result: remote });
  const [question] = useDialogs.getState().questions;
  expect(question).toMatchObject({ scope: ["names", "contents"], again: true });
  expect(question?.lines.at(-1)?.text).toBe("ai.consent.cloud");
  // It is never sent to the new one by itself.
  expect(requests).toEqual([]);
  await decide("once");
  expect(await accept()).toMatchObject({
    allowed: ["names", "contents"],
    service: cloud.baseUrl,
  });
  expect(kept.answer?.kind).toBe("started");
  // And that is remembered.
  ask();
  expect(await accept()).toMatchObject({ allowed: [] });
});

test("the service is the one of the question, also when it has changed since", async () => {
  await start(remote);
  ask();
  await settled();
  receiveAiStatus(elsewhere);
  await decide("once");
  expect(await fail("modelChanged")).toMatchObject({ service: cloud.baseUrl });
  await reply("ai.status", { result: elsewhere });
  expect(useDialogs.getState().questions[0]?.lines.at(-1)?.values).toEqual({
    provider: "relay.example.net",
  });
});

test("the host asks for what the settings here call allowed", async () => {
  await start(local, { "ai.readContents": "allow" });
  const kept = ask();
  await fail("consentRequired");
  expect(useDialogs.getState().questions[0]?.scope).toEqual(["names", "contents"]);
  await decide("once");
  // It cannot be satisfied: that must not go round in circles.
  await fail("consentRequired");
  expect(asked()).toEqual([]);
  expect(kept.answer).toMatchObject({ kind: "problem", problem: { text: "ai.problem.failed" } });
});

test("what is forbidden is said without a question", async () => {
  await start(local, { "ai.readContents": "deny" });
  const own = ask();
  await settled();
  expect(own.answer).toMatchObject({ problem: { text: "ai.denied.contents" } });
  await start(local, { "ai.readContents": "allow" });
  const kept = ask();
  await fail("notAllowed");
  expect(kept.answer).toMatchObject({ problem: { text: "ai.denied.contents" } });
});

test("a model that is not there comes before any question", async () => {
  await start({ ...local, local: { state: "verifying" } });
  const kept = ask();
  await settled();
  expect(kept.answer).toMatchObject({ problem: { text: "ai.problem.verifying" } });
  expect(asked()).toEqual([]);
});

test("the status is read when nobody knows it", async () => {
  await start(null, { "ai.readContents": "allow" });
  const kept = ask();
  await reply("ai.status", { error: { code: "internal" } });
  expect(kept.answer).toMatchObject({ problem: { text: "ai.problem.failed" } });
  const again = ask();
  await reply("ai.status", { result: local });
  await accept();
  expect(again.answer?.kind).toBe("started");
});

test("without AI the page closes", async () => {
  await start({ ...local, enabled: false });
  const before = ask();
  await settled();
  expect(before.answer).toEqual({ kind: "off" });
  await start(local, { "ai.readContents": "allow" });
  const kept = ask();
  await fail("unavailable");
  await reply("ai.status", { result: { ...local, enabled: false } });
  expect(kept.answer).toEqual({ kind: "off" });
});

test("what nobody has started opens no dialog", async () => {
  await start(local);
  const similar: AiRequest = {
    kind: "findSimilar",
    item: { kind: "path", path: "a.jpg" },
    within: null,
  };
  const about = { items: { images: 1 }, automatic: true };
  const kept = ask(similar, about);
  await settled();
  expect(kept.answer).toEqual({ kind: "needsConsent" });
  await start(local, { "ai.readImages": "allow" });
  const changed = ask(similar, about);
  await fail("modelChanged");
  await reply("ai.status", { result: remote });
  expect(changed.answer).toEqual({ kind: "modelChanged" });
  expect(asked()).toEqual([]);
});

test("finding out the command stops when the model changes", async () => {
  await start(local);
  const kept = ask({ kind: "interpret", description: "", items: [] }, { items: { files: 1 } });
  await fail("modelChanged");
  await reply("ai.status", { result: remote });
  expect(kept.answer).toEqual({ kind: "modelChanged" });
  expect(asked()).toEqual([]);
});

test("a newer request takes the question away, and a page that closes too", async () => {
  await start(local);
  const first = ask();
  await settled();
  const second = ask(summary("b"));
  await settled();
  expect(first.answer).toEqual({ kind: "cancelled" });
  expect(asked()).toHaveLength(1);
  session.close();
  await settled();
  expect(second.answer).toEqual({ kind: "cancelled" });
  expect(asked()).toEqual([]);
  expect(requests).toEqual([]);
});

test("a task that starts for a page that has closed is cancelled", async () => {
  await start(local, { "ai.readContents": "allow" });
  const kept = ask();
  await settled();
  session.close();
  await accept(3);
  expect(await reply("ai.cancel", { result: {} })).toEqual({ task: 3 });
  expect(kept.answer).toEqual({ kind: "cancelled" });
});

const setup = { ...cloud, apiKey: null };
const other = { provider: "other", baseUrl: "https://b.example.net", model: "m", apiKey: "k" };
const wide = { "ai.model": "cloud", "ai.readContents": "allow", "ai.readImages": "deny" };

test("another service: first the permissions, then the service, then the notice", async () => {
  await start(remote, wide);
  const saved = saveCloud(other, { reset: false });
  expect(await reply("settings.set", { result: {} })).toEqual({
    values: { "ai.readContents": "ask" },
  });
  expect(notices()).toEqual([]);
  expect(await reply("ai.setCloud", { result: elsewhere })).toEqual(other);
  expect(await saved).toBe(true);
  expect(notices()).toEqual(["ai.permissionReset"]);
  expect(useAi.getState().status).toEqual(elsewhere);
});

test("the service stays when the permissions cannot be stored", async () => {
  await start(remote, wide);
  const saved = saveCloud(other, { reset: false });
  await reply("settings.set", { error: { code: "diskFull" } });
  expect(await saved).toBe(false);
  expect(requests).toEqual([]);
  expect(useSettings.getState()["ai.readContents"]).toBe("allow");
});

test("a second attempt tells what the first one has changed", async () => {
  await start(remote, wide);
  const attempts = { reset: false };
  const first = saveCloud(other, attempts).catch(() => "failed");
  await reply("settings.set", { result: {} });
  await reply("ai.setCloud", { error: { code: "internal" } });
  expect(await first).toBe("failed");
  expect(useSettings.getState()["ai.readContents"]).toBe("ask");
  expect(notices()).toEqual([]);
  const second = saveCloud(other, attempts);
  await reply("ai.setCloud", { result: elsewhere });
  await second;
  expect(notices()).toEqual(["ai.permissionReset"]);
});

test("the permissions stay for the same service, and while the local model is used", async () => {
  await start(remote, wide);
  const same = saveCloud({ ...setup, model: "sample-small" }, { reset: false });
  await reply("ai.setCloud", { result: remote });
  await same;
  await start(local, { ...wide, "ai.model": "local" });
  const unused = saveCloud(other, { reset: false });
  await reply("ai.setCloud", { result: { ...elsewhere, place: "local" } });
  await unused;
  expect(notices()).toEqual([]);
});

test("a first setup counts as another service, and so does removing it", async () => {
  await start({ ...remote, cloud: null }, wide);
  const saved = saveCloud(other, { reset: false });
  await reply("settings.set", { result: {} });
  await reply("ai.setCloud", { result: elsewhere });
  await saved;
  await start(remote, wide);
  const removed = removeCloud({ reset: false });
  await reply("settings.set", { result: {} });
  await reply("ai.removeCloud", { result: { ...remote, cloud: null } });
  expect(await removed).toBe(true);
  expect(useAi.getState().status?.cloud).toBeNull();
});
