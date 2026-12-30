// Tabs that move between windows of the real application. The tests put windows below the pointer
// or beside it. Nothing here moves the pointer or presses keys.
import { expect, type Page, test } from "@playwright/test";
import {
  appPath,
  heard,
  launch,
  listen,
  newDataFolder,
  type RunningApp,
  removeFolder,
  request,
} from "./launch";
import { type AppWindow, appWindows, powershell } from "./windows";

const exe = appPath();
let data: string;
let app: RunningApp | undefined;

test.beforeEach(() => {
  data = newDataFolder();
});

test.afterEach(async () => {
  try {
    // One window is left for `close`, which waits for the application to stay with that one.
    for (const page of app?.page.context().pages() ?? []) {
      if (page === app?.page) continue;
      const closed = page.waitForEvent("close");
      await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
      await closed;
    }
    await app?.close();
  } finally {
    app = undefined;
    await removeFolder(data);
  }
});

const NATIVE = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -Namespace Tests -Name Pointer -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
[DllImport("user32.dll")] public static extern bool GetCursorPos(out Point point);
[DllImport("user32.dll")] public static extern bool SetWindowPos(
  IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
'@
$pointer = New-Object Tests.Pointer+Point
[void][Tests.Pointer]::GetCursorPos([ref]$pointer)
`;

/**
 * Puts a window above all others, without activating it, with its corner at a distance from the
 * pointer. Answers where the pointer is.
 */
const place = (handle: number, x: number, y: number) =>
  powershell(`${NATIVE}
foreach ($after in -2, -1) {
  [void][Tests.Pointer]::SetWindowPos([IntPtr]${handle}, [IntPtr]$after,
    $pointer.X + ${x}, $pointer.Y + ${y}, 900, 620, 0x10)
}
@{ x = $pointer.X; y = $pointer.Y } | ConvertTo-Json`) as { x: number; y: number };

const tab = { location: "C:\\", title: "文件" };

/** Moves a tab, and waits for the window that it gets. */
async function inNewWindow(from: Page, to: "newWindow" | "pointer"): Promise<Page> {
  const opened = from.context().waitForEvent("page");
  await request(from, "app.moveTab", { tab, to: { kind: to } });
  const page = await opened;
  await page.getByRole("main").waitFor();
  return page;
}

const seen = (pid: number) => appWindows(pid).filter((window) => window.visible);

/** The window that was not there before. */
const added = (pid: number, before: AppWindow[]) => {
  const window = seen(pid).find(({ handle }) => !before.some((old) => old.handle === handle));
  if (!window) throw new Error("There is no new window");
  return window;
};

test("a tab moves to a new window, and from there to a known one", async () => {
  app = await launch({ exe, data });
  const { page } = app;
  await request(page, "app.start", {});
  await listen(page, "app.tabReceived");
  const second = await inNewWindow(page, "newWindow");
  expect((await request(second, "app.start", {})).session).toEqual({ tabs: [tab] });

  const { windows } = await request(second, "app.windows", {});
  expect(windows).toHaveLength(2);
  expect(windows.filter(({ current }) => current)).toHaveLength(1);
  const first = windows.find(({ current }) => !current);
  expect(first?.title).toBe(await page.title());
  const id = first?.id ?? 0;
  await request(second, "app.moveTab", { tab, to: { kind: "window", id } });
  await expect.poll(() => heard(page)).toEqual([{ tab, at: null }]);
  // Kept already, although the page has not stored it.
  expect((await request(page, "app.start", {})).session).toEqual({ tabs: [tab] });

  const nowhere = request(second, "app.moveTab", { tab, to: { kind: "window", id: 99 } });
  await expect(nowhere).rejects.toThrow("notFound");
});

test("a dropped tab goes to the window below the pointer, or to a new one there", async () => {
  app = await launch({ exe, data });
  const { page, pid } = app;
  await request(page, "app.start", {});
  await listen(page, "app.tabReceived");
  const one = seen(pid);
  const second = await inNewWindow(page, "newWindow");
  await request(second, "app.start", {});
  const two = added(pid, one).handle;
  const first = one[0]?.handle ?? 0;

  place(two, -400, -300);
  const same = request(second, "app.moveTab", { tab, to: { kind: "pointer" } });
  await expect(same).rejects.toThrow("cancelled");

  place(first, -400, -300);
  await request(second, "app.moveTab", { tab, to: { kind: "pointer" } });
  await expect.poll(() => heard(page)).toEqual([{ tab, at: expect.anything() }]);
  const [{ at }] = (await heard(page)) as [{ at: { x: number; y: number } }];
  const ratio = await page.evaluate(() => devicePixelRatio);
  expect(Math.abs(at.x * ratio - 400)).toBeLessThan(20);
  expect(Math.abs(at.y * ratio - 300)).toBeLessThan(20);

  place(first, 60, 60);
  place(two, 60, 60);
  const before = seen(pid);
  const third = await inNewWindow(second, "pointer");
  expect((await request(third, "app.start", {})).session).toEqual({ tabs: [tab] });
  const window = added(pid, before);
  const pointer = place(window.handle, 0, 0);
  expect(window.left).toBeLessThanOrEqual(pointer.x);
  expect(window.top).toBeLessThanOrEqual(pointer.y);
});
