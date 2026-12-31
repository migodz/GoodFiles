// The frame of the window in the real application: layouts of Windows, resizing from the top edge
// and full screen. Asks Windows and sends messages to our own window. Nothing here moves the
// pointer or presses keys.
import { mkdirSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";
import { appPath, launch, type RunningApp, request } from "./launch";
import { powershell, windowState } from "./windows";

const OUT = "test-results/host";
const HTTOP = 12;
const HTTOPLEFT = 13;
const HTTOPRIGHT = 14;
const HTMAXBUTTON = 9;
const BUTTON = "GoodFiles.MaximizeButton";
const EDGE = "GoodFiles.TopEdge";

const FUNCTIONS = `
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Tests -Name Frame -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
[StructLayout(LayoutKind.Sequential)] public struct Area { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Area area);
[DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
[DllImport("user32.dll")] public static extern IntPtr SendMessage(
  IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(
  IntPtr window, System.Text.StringBuilder name, int length);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(
  IntPtr parent, IntPtr after, string type, string title);
'@
function Pack($point) { [IntPtr](($point.Y -shl 16) -bor ($point.X -band 0xFFFF)) }
`;

interface Hit {
  /** Class of the window that gets the pointer there. */
  type: string;
  /** Its answer to the question which part of the frame that is. */
  code: number;
}

/** What Windows finds at places in the window. A negative `x` counts from the right. */
function hits(pid: number, places: { x: number; y: number }[]): Hit[] {
  const list = places.map(({ x, y }) => `@(${Math.round(x)}, ${Math.round(y)})`).join(", ");
  return powershell(`${FUNCTIONS}
$window = (Get-Process -Id ${pid}).MainWindowHandle
$client = New-Object Tests.Frame+Area
[void][Tests.Frame]::GetClientRect($window, [ref]$client)
$all = @()
foreach ($place in @(${list}, $null)) {
  if ($null -eq $place) { continue }
  $point = New-Object Tests.Frame+Point
  $point.X = if ($place[0] -lt 0) { $client.Right + $place[0] } else { $place[0] }
  $point.Y = $place[1]
  [void][Tests.Frame]::ClientToScreen($window, [ref]$point)
  $found = [Tests.Frame]::WindowFromPoint($point)
  $name = New-Object System.Text.StringBuilder 256
  [void][Tests.Frame]::GetClassName($found, $name, 256)
  $code = [Tests.Frame]::SendMessage($found, 0x84, [IntPtr]::Zero, (Pack $point)).ToInt64()
  $all += @{ type = $name.ToString(); code = $code }
}
ConvertTo-Json -InputObject @($all)`) as Hit[];
}

/** Presses and releases the button for Windows, as its messages do. */
function click(pid: number) {
  powershell(`${FUNCTIONS}
$window = (Get-Process -Id ${pid}).MainWindowHandle
$button = [Tests.Frame]::FindWindowEx($window, [IntPtr]::Zero, '${BUTTON}', [NullString]::Value)
if ($button -eq [IntPtr]::Zero) { throw 'There is no button' }
$inside = New-Object Tests.Frame+Point
$inside.X = 4; $inside.Y = 4
[void][Tests.Frame]::SendMessage($button, 0xA1, [IntPtr]${HTMAXBUTTON}, [IntPtr]::Zero)
[void][Tests.Frame]::SendMessage($button, 0x202, [IntPtr]::Zero, (Pack $inside))
'true'`);
}

interface Heard {
  event: string;
  data: Record<string, unknown>;
}

const listen = (page: Page) =>
  page.evaluate(() => {
    const scope = globalThis as unknown as { chrome: { webview: EventTarget }; heard: Heard[] };
    scope.heard = [];
    scope.chrome.webview.addEventListener("message", (event) => {
      const { data } = event as MessageEvent;
      if (data.event) scope.heard.push(data);
    });
  });
const heard = async (page: Page, name: string) => {
  const all = await page.evaluate(() => (globalThis as unknown as { heard: Heard[] }).heard);
  return all.filter(({ event }) => event === name).map(({ data }) => data);
};

let app: RunningApp;
/** The button that the interface draws, in CSS pixels. */
let button: { x: number; y: number; width: number; height: number };
let scale: number;

test.beforeAll(async () => {
  mkdirSync(OUT, { recursive: true });
  app = await launch({ exe: appPath() });
  const { page } = app;
  await listen(page);
  windowState(app.pid, true);
  scale = await page.evaluate(() => devicePixelRatio);
  const box = await page.locator('[data-action="toggleMaximize"]').boundingBox();
  if (!box) throw new Error("The interface has no button to maximise the window");
  button = box;
});

test.afterAll(() => app?.close());

const middle = () => ({
  x: (button.x + button.width / 2) * scale,
  y: (button.y + button.height / 2) * scale,
});

test("Windows finds its button and the top edge over the page", async () => {
  await request(app.page, "app.setMaximizeButton", button);
  const [over, edge, left, right, page] = hits(app.pid, [
    middle(),
    { x: 400 * scale, y: 1 },
    { x: 1, y: 1 },
    { x: -2, y: 1 },
    { x: 400 * scale, y: 300 * scale },
  ]);
  expect(over).toEqual({ type: BUTTON, code: HTMAXBUTTON });
  expect(edge).toEqual({ type: EDGE, code: HTTOP });
  expect(left).toEqual({ type: EDGE, code: HTTOPLEFT });
  expect(right).toEqual({ type: EDGE, code: HTTOPRIGHT });
  expect(page?.type).not.toMatch(/^GoodFiles\./);
  // The overlays must not be visible.
  await app.page.screenshot({ path: `${OUT}/frame.png` });
});

test("the button maximises and restores, and the interface hears about it", async () => {
  const { page, pid } = app;
  click(pid);
  await expect
    .poll(() => heard(page, "app.windowStateChanged"))
    .toContainEqual(expect.objectContaining({ maximized: true }));
  const changes = await heard(page, "app.maximizeButtonChanged");
  expect(changes).toContainEqual({ hovered: true, pressed: true });
  expect(changes.at(-1)).toMatchObject({ pressed: false });

  const box = await page.locator('[data-action="toggleMaximize"]').boundingBox();
  if (!box) throw new Error("The button is gone");
  button = box;
  await request(page, "app.setMaximizeButton", button);
  const [top, corner, edge] = hits(pid, [
    { x: middle().x, y: 0 },
    { x: -1, y: 0 },
    { x: 400 * scale, y: 0 },
  ]);
  expect(top).toEqual({ type: BUTTON, code: HTMAXBUTTON });
  // The button to close belongs to the page, up to the corner of the screen.
  expect(corner?.type).not.toMatch(/^GoodFiles\./);
  expect(edge?.type).not.toMatch(/^GoodFiles\./);

  click(pid);
  await expect
    .poll(async () => (await heard(page, "app.windowStateChanged")).at(-1))
    .toMatchObject({ maximized: false });
});

// Fails as long as `title-bar.module.css` keeps a space between the button and the edges of the
// window. See section 4 of docs/design/foundations.md. Playwright reports it when the test passes
// for the first time; then remove `.fail`. The check above does not depend on this.
test.fail("in a maximised window the corner of the screen closes it", async () => {
  const { page } = app;
  const change = () => request(page, "app.windowAction", { action: "toggleMaximize" });
  const maximized = async () =>
    (await heard(page, "app.windowStateChanged")).at(-1)?.maximized === true;
  await change();
  await expect.poll(maximized).toBe(true);
  try {
    const action = await page.evaluate(() => {
      const found = document.elementFromPoint(document.documentElement.clientWidth - 1, 0);
      return found?.closest("[data-action]")?.getAttribute("data-action");
    });
    expect(action).toBe("close");
  } finally {
    await change();
    await expect.poll(maximized).toBe(false);
  }
});

test("nothing lies over the page in full screen or when the button is hidden", async () => {
  const { page, pid } = app;
  await request(page, "app.windowAction", { action: "toggleFullscreen" });
  for (const hit of hits(pid, [middle(), { x: 400 * scale, y: 0 }])) {
    expect(hit.type).not.toMatch(/^GoodFiles\./);
  }
  await request(page, "app.windowAction", { action: "toggleFullscreen" });
  expect(hits(pid, [{ x: 400 * scale, y: 1 }])[0]?.type).toBe(EDGE);

  await request(page, "app.setMaximizeButton", { ...button, width: 0 });
  expect(hits(pid, [middle()])[0]?.type).not.toBe(BUTTON);
});

test("a place that makes no sense is refused", async () => {
  const code = await request(app.page, "app.setMaximizeButton", { ...button, width: -1 }).catch(
    (error: Error) => error.message,
  );
  expect(code).toContain("invalidRequest");
});
