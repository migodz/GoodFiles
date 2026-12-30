// What the application keeps for its next start, in the real application.
import { rmSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, request } from "./launch";
import { appWindows, moveWindow } from "./windows";

const exe = appPath();
let data: string;
let app: RunningApp | undefined;

test.beforeEach(() => {
  data = newDataFolder();
});

test.afterEach(async () => {
  try {
    await app?.close();
  } finally {
    app = undefined;
    rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
});

const visible = (pid: number) => appWindows(pid).filter((window) => window.visible);

test("windows come back at their place", async () => {
  app = await launch({ exe, data });
  const [first] = visible(app.pid);
  if (!first) throw new Error("The application has no window");
  moveWindow(first.handle, 60, 40, 900, 620);
  await app.close();

  app = await launch({ exe, data });
  const [again] = visible(app.pid);
  expect(again).toMatchObject({ left: 60, top: 40, width: 900, height: 620, maximized: false });

  await request(app.page, "app.windowAction", { action: "toggleMaximize" });
  await expect.poll(() => visible(app?.pid ?? 0)[0]?.maximized).toBe(true);
  await app.close();
  app = await launch({ exe, data });
  expect(visible(app.pid)[0]?.maximized).toBe(true);
  await request(app.page, "app.windowAction", { action: "toggleMaximize" });
  await expect
    .poll(() => visible(app?.pid ?? 0)[0])
    .toMatchObject({ left: 60, top: 40, width: 900, height: 620 });
});
