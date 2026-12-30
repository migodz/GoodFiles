// What happens in the real application when a process of WebView2 ends. The tests end only
// processes of the application that they started.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, removeFolder, request } from "./launch";
import { appWindows, powershell } from "./windows";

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
    await removeFolder(data);
  }
});

const handles = (pid: number) =>
  appWindows(pid)
    .filter((window) => window.visible)
    .map((window) => window.handle)
    .sort();

/** Ends the process of the page. */
async function crashPage({ page }: RunningApp): Promise<void> {
  const crashed = page.waitForEvent("crash");
  const session = await page.context().newCDPSession(page);
  // Nobody is left to answer.
  session.send("Page.crash").catch(() => undefined);
  await crashed;
}

/** Ends the browser process, and the processes of all pages with it. */
async function crashBrowser({ page }: RunningApp): Promise<void> {
  const browser = page.context().browser();
  if (!browser) throw new Error("There is no connection");
  const gone = new Promise<void>((resolve) => browser.once("disconnected", () => resolve()));
  const session = await browser.newBrowserCDPSession();
  session.send("Browser.crash").catch(() => undefined);
  await gone;
}

/** Presses a button of the box that the application shows. Answers whether there is one. */
const answerBox = (pid: number, button: number) =>
  powershell(`
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -Namespace Tests -Name Box -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(
  IntPtr parent, IntPtr after, string type, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(
  IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern bool PostMessage(
  IntPtr window, uint message, IntPtr w, IntPtr l);
'@
$found = $false
$window = [IntPtr]::Zero
while (-not $found) {
  $window = [Tests.Box]::FindWindowEx([IntPtr]::Zero, $window, '#32770', 'GoodFiles')
  if ($window -eq [IntPtr]::Zero) { break }
  $process = [uint32]0
  [void][Tests.Box]::GetWindowThreadProcessId($window, [ref]$process)
  if ($process -eq ${pid}) {
    $found = [Tests.Box]::PostMessage($window, 0x111, [IntPtr]${button}, [IntPtr]::Zero)
  }
}
ConvertTo-Json $found`) as boolean;

const RETRY = 4;

/** What the application has kept about its crashes. */
function reports(): unknown[] {
  const folder = join(data, "reports");
  if (!existsSync(folder)) return [];
  return readdirSync(folder).map((name) => JSON.parse(readFileSync(join(folder, name), "utf8")));
}

test("a page whose process ends loads again with its tabs", async () => {
  app = await launch({ exe, data });
  const before = handles(app.pid);
  const session = { tabs: [{ location: join(data, "..") }] };
  await request(app.page, "app.start", {});
  await request(app.page, "app.saveSession", { session });
  await crashPage(app);
  const page = await app.reconnect();
  expect((await request(page, "app.start", {})).session).toEqual(session);
  expect(handles(app.pid)).toEqual(before);
});

test("all windows come back when the browser process ends", async () => {
  app = await launch({ exe, data });
  const opened = app.page.context().waitForEvent("page");
  await request(app.page, "app.openWindow", {});
  const second = await opened;
  await second.getByRole("main").waitFor();
  await expect.poll(() => handles(app?.pid ?? 0)).toHaveLength(2);
  const before = handles(app.pid);
  for (const [index, page] of [app.page, second].entries()) {
    await request(page, "app.start", {});
    await request(page, "app.saveSession", { session: { tabs: [index] } });
  }

  await crashBrowser(app);
  const context = (await app.reconnect()).context();
  await expect.poll(() => context.pages().length).toBe(2);
  const sessions = [];
  for (const page of context.pages()) {
    await page.getByRole("main").waitFor();
    sessions.push((await request(page, "app.start", {})).session);
  }
  expect(sessions).toHaveLength(2);
  expect(sessions).toEqual(expect.arrayContaining([{ tabs: [0] }, { tabs: [1] }]));
  expect(handles(app.pid)).toEqual(before);

  // One is left for the end of the test.
  const other = context.pages().find((page) => page !== app?.page);
  const closed = other?.waitForEvent("close");
  if (other) await request(other, "app.windowAction", { action: "close" }).catch(() => undefined);
  await closed;
});

test("after several crashes the person decides whether to try again", async () => {
  test.setTimeout(180_000);
  app = await launch({ exe, data });
  const { pid } = app;
  for (let time = 0; time < 3; time += 1) {
    await crashBrowser(app);
    await app.reconnect();
    // Crashes within a second count as one.
    await app.page.waitForTimeout(1200);
  }
  expect(answerBox(pid, RETRY)).toBe(false);
  expect(reports()).toEqual([]);
  await crashBrowser(app);
  await expect.poll(() => answerBox(pid, RETRY), { timeout: 20_000 }).toBe(true);
  await app.reconnect();
  expect(handles(pid)).toHaveLength(1);

  // It may be read while it is written.
  await expect(() =>
    expect(reports()).toEqual([expect.objectContaining({ cause: "interface" })]),
  ).toPass({ timeout: 5000 });
  // Without a path, for example.
  expect(JSON.stringify(reports())).not.toContain("\\");
});
