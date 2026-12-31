// What Windows and other applications ask of the real application: drops and the global shortcut.
// Puts our own windows below the pointer and sends messages to windows of the tests and of the
// application. Nothing here moves the pointer or presses keys.
import { realpathSync, writeFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";
import type { DragOver } from "../../ui/packages/contracts/src/generated.ts";
import {
  appPath,
  heard,
  launch,
  listen,
  newDataFolder,
  type RunningApp,
  removeFolder,
  request,
  startAgain,
} from "./launch";
import { appWindows, powershell } from "./windows";

const exe = appPath();
let data: string;
let app: RunningApp | undefined;

const FUNCTIONS = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -Namespace Tests -Name System -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetWindowPos(
  IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(
  IntPtr parent, IntPtr after, string type, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(
  IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern bool PostMessage(
  IntPtr window, uint message, IntPtr w, IntPtr l);
'@
function Owner($window) {
  $process = [uint32]0
  [void][Tests.System]::GetWindowThreadProcessId($window, [ref]$process)
  $process
}
`;

const DRAG = `
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

public class Layer {
  public string type;
  public uint process;
  public bool registered;
  // What Windows keeps at the window for the drop target, and whose window a value names.
  public string[] kept;
}

public class Source : Control {
  [StructLayout(LayoutKind.Sequential)] public struct Input {
    public int Size, Flags;
    public IntPtr Active, Focus, Capture, Menu, Move, Caret;
    public int Left, Top, Right, Bottom;
  }
  delegate bool EachProperty(IntPtr window, IntPtr name, IntPtr value, IntPtr data);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint which);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(
    IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetProp(
    IntPtr window, string name);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int EnumPropsEx(
    IntPtr window, EachProperty each, IntPtr data);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(
    IntPtr window, out uint process);
  [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref Input input);
  [DllImport("user32.dll")] static extern bool PostMessage(
    IntPtr window, uint message, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr window, ref Point point);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();

  public readonly HashSet<string> Effects = new HashSet<string>();
  DateTime end;

  static uint Owner(IntPtr window) {
    uint process;
    return GetWindowThreadProcessId(window, out process) == 0 ? 0 : process;
  }

  // From the innermost window below the pointer to the outermost, as Windows looks for a target.
  public static Layer[] Layers() {
    var layers = new List<Layer>();
    for (var window = WindowFromPoint(Cursor.Position); window != IntPtr.Zero;) {
      var name = new StringBuilder(256);
      GetClassName(window, name, name.Capacity);
      var kept = new List<string>();
      EnumPropsEx(window, delegate(IntPtr w, IntPtr key, IntPtr value, IntPtr data) {
        // Small numbers are atoms, not texts.
        if ((ulong)key.ToInt64() <= 0xffff) return true;
        var text = Marshal.PtrToStringUni(key);
        if (text.StartsWith("Ole")) kept.Add(text + " " + Owner(value));
        return true;
      }, IntPtr.Zero);
      layers.Add(new Layer {
        type = name.ToString(),
        process = Owner(window),
        registered = GetProp(window, "OleDropTargetInterface") != IntPtr.Zero,
        kept = kept.ToArray()
      });
      var root = GetAncestor(window, 2);
      window = window == root ? IntPtr.Zero : GetAncestor(window, 1);
    }
    return layers.ToArray();
  }

  protected override void OnGiveFeedback(GiveFeedbackEventArgs e) {
    Effects.Add(e.Effect.ToString());
  }

  // Never a drop: the drag is cancelled when its time is over.
  protected override void OnQueryContinueDrag(QueryContinueDragEventArgs e) {
    e.Action = DateTime.UtcNow < end ? DragAction.Continue : DragAction.Cancel;
  }

  // Drags a file over the place where the pointer is. Windows looks again at every message, so
  // this thread gets some, which go to nobody else.
  public string Drag(string file, int milliseconds) {
    if (Application.OleRequired() != ApartmentState.STA) throw new InvalidOperationException();
    end = DateTime.UtcNow.AddMilliseconds(milliseconds);
    var thread = GetCurrentThreadId();
    var over = false;
    var messages = new Thread(delegate() {
      while (!Volatile.Read(ref over)) {
        var input = new Input();
        input.Size = Marshal.SizeOf(typeof(Input));
        if (GetGUIThreadInfo(thread, ref input) && input.Capture != IntPtr.Zero) {
          // Where the pointer is, as this window counts: Windows looks for a target there.
          var at = Cursor.Position;
          ScreenToClient(input.Capture, ref at);
          var place = (IntPtr)((at.Y << 16) | (at.X & 0xffff));
          PostMessage(input.Capture, 0x200, IntPtr.Zero, place);
          // Escape, in case that Windows asks only after a key.
          if (DateTime.UtcNow > end) PostMessage(input.Capture, 0x100, (IntPtr)27, IntPtr.Zero);
        }
        Thread.Sleep(20);
      }
    });
    messages.IsBackground = true;
    messages.Start();
    try {
      var files = new StringCollection();
      files.Add(file);
      var data = new DataObject();
      data.SetFileDropList(files);
      return DoDragDrop(data, DragDropEffects.Copy).ToString();
    } finally {
      Volatile.Write(ref over, true);
      messages.Join();
    }
  }
}
'@
`;

interface Drag {
  /** From the innermost window below the pointer to the outermost. */
  layers: { type: string; process: number; registered: boolean; kept: string[] }[];
  /** What the target has answered while the file was over it. */
  effects: string[];
  result: string;
}

/** From the corner of the window to the pointer. */
const FROM_CORNER = { x: 400, y: 300 };

/**
 * Puts the window below the pointer and drags a file over it the way every application does,
 * from another process. The pointer stays where it is, and the file is not dropped.
 */
function dragOver(pid: number, file: string): Drag {
  const drag = powershell(`${FUNCTIONS}${DRAG}
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$window = (Get-Process -Id ${pid}).MainWindowHandle
$pointer = [Windows.Forms.Cursor]::Position
foreach ($after in -2, -1) {
  [void][Tests.System]::SetWindowPos($window, [IntPtr]$after,
    $pointer.X - ${FROM_CORNER.x}, $pointer.Y - ${FROM_CORNER.y}, 900, 620, 0x10)
}
$layers = [Source]::Layers()
$source = New-Object Source
$result = $source.Drag('${file.replaceAll("'", "''")}', 2000)
@{ layers = @($layers); effects = @($source.Effects); result = $result } |
  ConvertTo-Json -Depth 4`) as Drag;
  // For the log, also when everything works: which windows there are depends on WebView2.
  process.stdout.write(`Drag over process ${pid}: ${JSON.stringify(drag)}\n`);
  return drag;
}

/** Lets a page accept every drag, as the interface does for a folder. */
const acceptDrags = (page: Page) =>
  page.evaluate(() => {
    interface WebView extends EventTarget {
      postMessage(message: unknown): void;
    }
    const { webview } = (globalThis as unknown as { chrome: { webview: WebView } }).chrome;
    let id = 2_000_000_000;
    webview.addEventListener("message", (event) => {
      if ((event as MessageEvent).data.event !== "shell.dragOver") return;
      id += 1;
      const params = { effect: "copy", name: null };
      webview.postMessage({ id, method: "shell.setDropTarget", params });
    });
  });

/** What Windows sends when somebody presses the shortcut. */
function pressShortcut(pid: number): void {
  powershell(`${FUNCTIONS}
$window = [IntPtr]::Zero
do {
  $window = [Tests.System]::FindWindowEx([IntPtr]-3, $window, 'GoodFiles.Shortcut', [NullString]::Value)
  if ($window -eq [IntPtr]::Zero) { throw 'Nothing waits for the shortcut' }
} until ((Owner $window) -eq ${pid})
[Tests.System]::PostMessage($window, 0x312, [IntPtr]1, [IntPtr]::Zero) | ConvertTo-Json`);
}

const visible = (pid: number) => appWindows(pid).map((window) => window.visible);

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

test("a drag over the interface reaches the application and not WebView2", async () => {
  app = await launch({ exe, data });
  const { page, pid } = app;
  // The folder for temporary files can have a short name, which the application writes out.
  // Not in the temporary folder: what applications drag from there can be gone after the drop,
  // so its contents are fetched and the page gets no paths.
  const place = test.info().outputPath("文件.txt");
  writeFileSync(place, "");
  const file = realpathSync.native(place);
  const check = async () => {
    await listen(page, "shell.dragOver");
    await acceptDrags(page);
    const { layers, effects, result } = dragOver(pid, file);
    // The pointer is over a window of WebView2.
    expect(layers.some(({ process }) => process !== pid)).toBe(true);
    await expect
      .poll(async () => ((await heard(page)) as DragOver[]).at(-1)?.phase, {
        message: JSON.stringify(layers),
      })
      .toBe("leave");
    const events = (await heard(page)) as DragOver[];
    expect(events[0]).toMatchObject({ phase: "enter", paths: [file], allowed: ["copy"] });
    expect(new Set(events.map(({ phase }) => phase))).toEqual(new Set(["enter", "over", "leave"]));
    const ratio = await page.evaluate(() => devicePixelRatio);
    expect(Math.abs((events[0]?.x ?? 0) * ratio - FROM_CORNER.x)).toBeLessThan(20);
    expect(Math.abs((events[0]?.y ?? 0) * ratio - FROM_CORNER.y)).toBeLessThan(20);
    // The answer of the page reaches the source, and cancelling drops nothing.
    expect(effects).toContain("Copy");
    expect(result).toBe("None");
  };
  await check();
  // A page that loads again brings new windows.
  await page.reload();
  await page.getByRole("main").waitFor();
  await check();
});

test("the global shortcut shows a window and tells its page", async () => {
  app = await launch({ exe, data });
  const { page, pid } = app;
  await request(page, "shell.globalShortcut", {});
  await listen(page, "shell.globalShortcutPressed");
  pressShortcut(pid);
  await expect.poll(() => heard(page)).toEqual([{}]);
  expect(visible(pid)).toEqual([true]);

  const next = page.context().waitForEvent("page");
  await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
  const prepared = await next;
  await prepared.getByRole("main").waitFor({ state: "attached" });
  await expect.poll(() => visible(pid)).toEqual([false]);
  await listen(prepared, "shell.globalShortcutPressed");
  pressShortcut(pid);
  await expect.poll(() => visible(pid)).toEqual([true]);
  await expect.poll(() => heard(prepared)).toEqual([{}]);
  expect(await startAgain(exe, data, ["--quit"])).toBe(0);
  app = undefined;
});
