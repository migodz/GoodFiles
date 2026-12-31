import type { AiStatus, ErrorCode, LocalModel } from "@goodfiles/contracts";
import { Translator } from "@goodfiles/i18n";
import { expect, test } from "vitest";
import en from "./messages/en.json";
import zh from "./messages/zh-CN.json";
import { deniedProblem, modelProblem, problemOf } from "./problem";

const text = new Translator("zh-CN", zh);
const messages: Record<string, string> = zh;
const english: Record<string, string> = en;
const ready: AiStatus = {
  enabled: true,
  place: "local",
  local: { state: "installed", bytes: 1 },
  cloud: null,
  providers: [],
};
const remote: AiStatus = {
  ...ready,
  place: "cloud",
  cloud: {
    provider: "sample",
    providerName: "Sample Cloud",
    baseUrl: "https://api.example.com",
    model: "sample-large",
  },
};
const amounts = { doneBytes: 1, totalBytes: 4 };
const failed = (code: ErrorCode): LocalModel => ({ state: "failed", error: { code }, ...amounts });

test("a model that cannot be used says why, and what helps", () => {
  const say = (local: LocalModel) => {
    const problem = modelProblem({ ...ready, local }, text);
    return problem && [text.t(problem.text, problem.values), text.t(problem.action?.text ?? "")];
  };
  expect(say(ready.local)).toBeNull();
  expect(say({ state: "notInstalled", downloadBytes: 1024 })).toEqual([
    "尚未安装本地模型，AI 功能无法使用。下载需要 1 KB 空间。",
    "下载模型",
  ]);
  expect(say({ state: "downloading", ...amounts })).toEqual([
    "正在下载本地模型，已完成 25%。完成后可使用 AI 功能。",
    "查看进度",
  ]);
  expect(say({ state: "downloading", doneBytes: 0, totalBytes: 0 })?.[0]).toContain("0%");
  expect(say({ state: "paused", ...amounts })?.[1]).toBe("继续下载");
  expect(say({ state: "verifying" })?.[1]).toBe("查看进度");
  expect(say({ state: "outdated", bytes: 1, downloadBytes: 2048 })?.[0]).toContain("2 KB");
  expect(say(failed("diskFull"))?.[0]).toContain("磁盘空间不足");
  expect(say(failed("corrupt"))?.[1]).toBe("重新下载");
  expect(say(failed("network"))?.[0]).toContain("检查网络连接");
});

test("the model that is not chosen does not matter", () => {
  const missing: LocalModel = { state: "notInstalled", downloadBytes: 1 };
  expect(modelProblem({ ...remote, local: missing }, text)).toBeNull();
  expect(modelProblem({ ...ready, place: "cloud" }, text)?.text).toBe(
    "ai.problem.cloudNotConfigured",
  );
});

test("each error has its text and what can be done", () => {
  const find = (code: ErrorCode, status: AiStatus | null = remote) => {
    const { text: key, values, action } = problemOf({ code }, status, text);
    return [key.replace("ai.problem.", ""), action && (action.run === "again" ? "again" : "leads")]
      .concat(values ? [JSON.stringify(values)] : [])
      .filter(Boolean)
      .join(" ");
  };
  const service = '{"provider":"Sample Cloud"}';
  expect(find("outOfMemory", ready)).toBe("loadFailed again");
  expect(find("modelUnsupported")).toBe("unsupported leads");
  expect(find("unauthorized")).toBe("keyInvalid leads");
  expect(find("network")).toBe(`unreachable again ${service}`);
  expect(find("rateLimited")).toBe(`rateLimited again ${service}`);
  // Only waiting helps.
  expect(find("quotaExceeded")).toBe(`quota ${service}`);
  expect(find("excluded")).toBe("excluded leads");
  expect(find("planExpired")).toBe("planExpired again");
  expect(find("internal")).toBe("failed again");
  expect(find("internal", null)).toBe("failed again");
  // Without a service there is nobody to name.
  expect(find("network", ready)).toBe("failed again");
  expect(find("modelMissing", { ...ready, local: { state: "verifying" } })).toBe("verifying leads");
  expect(find("modelMissing", ready)).toBe("failed again");
});

test("every text that a problem can have exists", () => {
  const codes: ErrorCode[] = [
    "outOfMemory",
    "modelUnsupported",
    "unauthorized",
    "network",
    "rateLimited",
    "quotaExceeded",
    "excluded",
    "planExpired",
    "internal",
  ];
  const problems = [
    ...codes.map((code) => problemOf({ code }, remote, text)),
    ...(["names", "contents", "images"] as const).map(deniedProblem),
  ];
  for (const { text: key, action } of problems) {
    for (const each of [key, action?.text ?? key]) {
      expect(messages[each], each).toBeTruthy();
      expect(english[each], each).toBeTruthy();
    }
  }
});
