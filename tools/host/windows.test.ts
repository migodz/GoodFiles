import { expect, test } from "vitest";
import { byKind } from "./windows";

test("memory is added up for each kind of process", () => {
  const MB = 1024 * 1024;
  const WebView = "msedgewebview2.exe";
  const { total, kinds } = byKind([
    { name: "goodfiles.exe", type: "browser", bytes: 10 * MB },
    { name: WebView, type: "browser", bytes: 40 * MB },
    { name: WebView, type: "renderer", bytes: 100 * MB },
    { name: WebView, type: "gpu-process", bytes: 60 * MB },
    { name: WebView, type: "utility", bytes: 5 * MB },
    { name: WebView, type: "utility", bytes: 7 * MB },
    { name: WebView, type: "unknown", bytes: MB },
  ]);
  expect(total).toBe(223);
  expect(kinds).toEqual({
    "goodfiles.exe": 10,
    "WebView2 browser": 40,
    "WebView2 renderer": 100,
    "WebView2 gpu-process": 60,
    "WebView2 utility": 12,
    "WebView2 unknown": 1,
  });
});
