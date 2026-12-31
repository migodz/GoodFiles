import type { AiStatus } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import {
  type CloudForm,
  failureOfTest,
  formOf,
  keyHintOf,
  keyRuleOf,
  setupOf,
  suggestedBy,
} from "./cloud-form";

const providers: AiStatus["providers"] = [
  { id: "sample", name: "Sample Cloud", baseUrl: "https://api.example.com/v1", models: ["l", "s"] },
  { id: "other", name: "", baseUrl: "", models: [] },
];
const empty = { cloud: null, providers };
const stored = {
  cloud: {
    provider: "sample",
    providerName: "Sample Cloud",
    baseUrl: "https://api.example.com/v1",
    model: "mine",
  },
  providers,
};
const form: CloudForm = formOf(stored);

test("it begins with what is stored, or with the first suggestion", () => {
  expect(form).toEqual({
    provider: "sample",
    baseUrl: "https://api.example.com/v1",
    model: "mine",
    apiKey: "",
  });
  expect(formOf(empty)).toEqual({ ...form, model: "l" });
  expect(formOf({ cloud: null, providers: [] }).provider).toBe("");
});

test("another provider brings its suggestions and takes no key along", () => {
  expect(suggestedBy("sample", stored)).toEqual({ ...form, model: "l" });
  expect(suggestedBy("other", stored)).toEqual({
    provider: "other",
    baseUrl: "",
    model: "",
    apiKey: "",
  });
});

test("a stored key stays with its service", () => {
  const at = (change: Partial<CloudForm>, status = stored as typeof stored | typeof empty) => {
    const changed = { ...form, ...change };
    return [keyRuleOf(changed, status), keyHintOf(changed, status).replace("ai.cloud.apiKey", "")];
  };
  expect(at({})).toEqual(["stored", "Description"]);
  expect(at({ baseUrl: "https://api.example.com/v2" })).toEqual(["stored", "Description"]);
  expect(at({ baseUrl: "https://relay.example.net/v1" })).toEqual(["required", "Required"]);
  expect(at({ provider: "other" })).toEqual(["optional", "Optional"]);
  // Nobody has entered one before.
  expect(at({}, empty)).toEqual(["required", "Description"]);
  expect(at({ provider: "other" }, empty)).toEqual(["optional", "Optional"]);
});

test("what is missing keeps it from being sent", () => {
  expect(setupOf({ ...form, baseUrl: " " }, stored)).toBeNull();
  expect(setupOf({ ...form, model: "" }, stored)).toBeNull();
  expect(setupOf({ ...form, baseUrl: "https://relay.example.net" }, stored)).toBeNull();
  expect(setupOf({ ...form, apiKey: "  " }, empty)).toBeNull();
});

test("the key is new, kept or none at all", () => {
  expect(setupOf(form, stored)?.apiKey).toBeNull();
  expect(setupOf({ ...form, apiKey: " new " }, stored)?.apiKey).toBe("new");
  const own = { provider: "other", baseUrl: " http://localhost:8080 ", model: " m ", apiKey: "" };
  expect(setupOf(own, stored)).toEqual({
    provider: "other",
    baseUrl: "http://localhost:8080",
    model: "m",
    apiKey: "",
  });
});

test("a test that fails says why, with the server that was tried", () => {
  const moved = { ...form, baseUrl: "https://relay.example.net/v1" };
  const relay = { provider: "relay.example.net" };
  expect(failureOfTest("unauthorized", form, stored)).toEqual({ text: "ai.cloud.keyInvalid" });
  expect(failureOfTest("network", form, stored)).toEqual({
    text: "ai.problem.unreachable",
    values: { provider: "Sample Cloud" },
  });
  expect(failureOfTest("rateLimited", moved, stored).values).toEqual(relay);
  expect(failureOfTest("quotaExceeded", moved, stored).text).toBe("ai.problem.quota");
  expect(failureOfTest("notFound", form, stored)).toEqual({ text: "ai.cloud.testFailed" });
});
