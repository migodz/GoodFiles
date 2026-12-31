// Asks Windows about the running application. Uses PowerShell, so that neither the product nor
// the tools need code for it. Nothing here moves the pointer or presses keys.
import { execFile, execFileSync, spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { promisify } from "node:util";

const FUNCTIONS = `
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Tests -Name Native -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
[StructLayout(LayoutKind.Sequential)] public struct Area { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Area area);
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
[DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
[DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint which);
[DllImport("user32.dll")] public static extern bool SetWindowPos(
  IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr window);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(
  IntPtr parent, IntPtr after, string type, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(
  IntPtr window, out uint process);
'@
`;

/**
 * Puts `$window` above all others; keeps position, size and focus. Making it topmost (-1) does
 * not raise the window of an application in the background, unless it is first made an ordinary
 * one (-2).
 */
const RAISE = `
foreach ($place in -2, -1) {
  [void][Tests.Native]::SetWindowPos($window, [IntPtr]$place, 0, 0, 0, 0, 0x13)
}
`;

const PROGRAM = "powershell.exe";
const LIMIT = { timeout: 60_000, windowsHide: true };

/**
 * Encoded, so that no quoting rule can change the script. Errors arrive as text and without
 * reports of progress, which would hide them.
 */
export const encoded = (script: string): string[] => [
  "-NoProfile",
  "-NonInteractive",
  "-OutputFormat",
  "Text",
  "-EncodedCommand",
  Buffer.from(`$ProgressPreference = 'SilentlyContinue'\n${script}`, "utf16le").toString("base64"),
];

/** Runs a script whose output is one JSON value. */
export function powershell(script: string): unknown {
  return JSON.parse(execFileSync(PROGRAM, encoded(script), { encoding: "utf8", ...LIMIT }));
}

/** The same without holding up the test, for what happens while a request is not answered yet. */
export async function powershellBeside(script: string): Promise<unknown> {
  const run = promisify(execFile);
  const { stdout } = await run(PROGRAM, encoded(script), { encoding: "utf8", ...LIMIT });
  return JSON.parse(stdout);
}

export interface WindowState {
  /** Distance from the top of the window to the interface. A title bar would be there. */
  titleBar: number;
  /** Another window lies over part of this one. */
  covered: boolean;
}

/** `raise` first puts the window above all others, without activating it. */
export function windowState(pid: number, raise = false): WindowState {
  return powershell(`${FUNCTIONS}
$window = (Get-Process -Id ${pid}).MainWindowHandle
if ($window -eq 0) { throw 'The application has no window' }
if (${raise ? "$true" : "$false"}) {
  ${RAISE}
}
$area = New-Object Tests.Native+Area
[void][Tests.Native]::GetWindowRect($window, [ref]$area)
$client = New-Object Tests.Native+Point
[void][Tests.Native]::ClientToScreen($window, [ref]$client)
$covered = $false
foreach ($x in 0.1, 0.5, 0.9) { foreach ($y in 0.1, 0.5, 0.9) {
  $point = New-Object Tests.Native+Point
  $point.X = $area.Left + ($area.Right - $area.Left) * $x
  $point.Y = $area.Top + ($area.Bottom - $area.Top) * $y
  if ([Tests.Native]::GetAncestor([Tests.Native]::WindowFromPoint($point), 2) -ne $window) {
    $covered = $true
  }
} }
@{ titleBar = $client.Y - $area.Top; covered = $covered } | ConvertTo-Json`) as WindowState;
}

export interface AppWindow {
  handle: number;
  visible: boolean;
  maximized: boolean;
  left: number;
  top: number;
  width: number;
  height: number;
}

/** All windows of the application, also those that wait in the background. */
export function appWindows(pid: number): AppWindow[] {
  return powershell(`${FUNCTIONS}
$all = @()
$window = [IntPtr]::Zero
while ($true) {
  $window = [Tests.Native]::FindWindowEx([IntPtr]::Zero, $window, 'GoodFiles.Window', [NullString]::Value)
  if ($window -eq [IntPtr]::Zero) { break }
  $process = [uint32]0
  [void][Tests.Native]::GetWindowThreadProcessId($window, [ref]$process)
  if ($process -ne ${pid}) { continue }
  $area = New-Object Tests.Native+Area
  [void][Tests.Native]::GetWindowRect($window, [ref]$area)
  $all += @{
    handle = $window.ToInt64()
    visible = [Tests.Native]::IsWindowVisible($window)
    maximized = [Tests.Native]::IsZoomed($window)
    left = $area.Left
    top = $area.Top
    width = $area.Right - $area.Left
    height = $area.Bottom - $area.Top
  }
}
ConvertTo-Json -InputObject @($all)`) as AppWindow[];
}

/** Moves a window without activating it. */
export function moveWindow(
  handle: number,
  left: number,
  top: number,
  width: number,
  height: number,
) {
  powershell(`${FUNCTIONS}
[Tests.Native]::SetWindowPos([IntPtr]${handle}, [IntPtr]::Zero, ${left}, ${top}, ${width}, ${height}, 0x14) |
  ConvertTo-Json`);
}

/** The processes that a process has started and that still run. */
export const childProcesses = (pid: number): number[] =>
  powershell(`
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$found = Get-CimInstance Win32_Process -Filter 'ParentProcessId = ${pid}'
ConvertTo-Json -InputObject @($found | ForEach-Object { $_.ProcessId })`) as number[];

export interface Raiser {
  /** Says which application to wait for. Its first window is raised as soon as it appears. */
  raise(pid: number): void;
  /** Settles when the window was raised, or when there is nothing left to wait for. */
  finished: Promise<void>;
  /** Ends the waiting. Does nothing when it has finished. */
  stop(): void;
}

/**
 * Prepares to put the window of an application that does not run yet above all others, without
 * activating it. Loading takes PowerShell about as long as the application needs to start, so it
 * is done when this returns. Its process ends with the window, after a time limit, or with ours.
 */
export async function prepareRaise(): Promise<Raiser> {
  const helper = spawn(
    PROGRAM,
    // Without the format, PowerShell reads the input itself and the script gets nothing.
    [
      "-InputFormat",
      "None",
      ...encoded(`${FUNCTIONS}
[Console]::Out.WriteLine('ready')
$line = [Console]::In.ReadLine()
if (-not $line) { exit }
$app = Get-Process -Id ([int]$line)
$limit = [DateTime]::UtcNow.AddSeconds(30)
while (-not $app.HasExited -and [DateTime]::UtcNow -lt $limit) {
  $app.Refresh()
  $window = $app.MainWindowHandle
  if ($window -ne 0) {
    ${RAISE}
    exit
  }
  Start-Sleep -Milliseconds 10
}`),
    ],
    { stdio: ["pipe", "pipe", "inherit"], ...LIMIT },
  );
  // Writing to a process that has ended fails; `finished` tells the same.
  helper.stdin.on("error", () => undefined);
  const finished = new Promise<void>((resolve) => {
    helper.once("error", () => resolve());
    helper.once("exit", () => resolve());
  });
  const ready = new Promise<boolean>((resolve) => {
    createInterface(helper.stdout).once("line", (line) => resolve(line === "ready"));
    finished.then(() => resolve(false));
  });
  if (!(await ready)) {
    helper.kill();
    throw new Error("PowerShell did not start, so the window cannot be raised");
  }
  return {
    raise: (pid) => helper.stdin.end(`${pid}\n`),
    finished,
    stop: () => helper.kill(),
  };
}

export interface Process {
  name: string;
  /** What WebView2 uses it for. */
  type: string;
  /** Memory that no other process shares. */
  bytes: number;
}

/** Memory in MB, together and for each kind of process. */
export interface Memory {
  total: number;
  kinds: Record<string, number>;
}

/** Adds up processes of the same kind: WebView2 starts several helpers. */
export function byKind(processes: readonly Process[]): Memory {
  const memory: Memory = { total: 0, kinds: {} };
  for (const { name, type, bytes } of processes) {
    const kind = name.toLowerCase() === "msedgewebview2.exe" ? `WebView2 ${type}` : name;
    const size = bytes / 1024 / 1024;
    memory.total += size;
    memory.kinds[kind] = (memory.kinds[kind] ?? 0) + size;
  }
  return memory;
}

/** Memory that the application and the WebView2 processes it started do not share. */
export function privateMemory(pid: number): Memory {
  const processes = powershell(`
$ErrorActionPreference = 'Stop'
$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine
$ids = @(${pid})
for ($i = 0; $i -lt $ids.Count; $i++) {
  $ids += @($all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and $ids -notcontains $_.ProcessId } |
    ForEach-Object { $_.ProcessId })
}
$found = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process |
  Where-Object { $ids -contains $_.IDProcess } | ForEach-Object {
    $figures = $_
    $process = $all | Where-Object { $_.ProcessId -eq $figures.IDProcess }
    # The line itself can contain any path, which would arrive in another encoding.
    $type = if ($process.CommandLine -match '--type=([a-z-]+)') { $Matches[1] }
      elseif ($process.CommandLine) { 'browser' } else { 'unknown' }
    @{ name = $process.Name; type = $type; bytes = $figures.WorkingSetPrivate }
  })
ConvertTo-Json -InputObject $found`) as Process[];
  const memory = byKind(processes);
  if (!(memory.total > 0)) {
    throw new Error("Windows gives no memory figures; its performance counters may be off");
  }
  return memory;
}

const CLIPBOARD = `
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
function Done { ConvertTo-Json $true }
`;

/** What other programs find on the clipboard. */
export function clipboardFiles(): { paths: string[]; effect: number } {
  return powershell(`${CLIPBOARD}
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$data = [Windows.Forms.Clipboard]::GetDataObject()
$effect = $data.GetData('Preferred DropEffect')
@{
  paths = @([Windows.Forms.Clipboard]::GetFileDropList())
  effect = $(if ($effect) { $effect.ReadByte() } else { 0 })
} | ConvertTo-Json`) as { paths: string[]; effect: number };
}

/** Fills the clipboard the way File Explorer does for "cut". */
export function cutFiles(paths: string[]): void {
  const quoted = paths.map((path) => `'${path.replaceAll("'", "''")}'`);
  powershell(`${CLIPBOARD}
$data = New-Object Windows.Forms.DataObject
$list = New-Object Collections.Specialized.StringCollection
$list.AddRange([string[]](${quoted.join(", ")}))
$data.SetFileDropList($list)
$data.SetData('Preferred DropEffect', (New-Object IO.MemoryStream (,[byte[]](2, 0, 0, 0))))
[Windows.Forms.Clipboard]::SetDataObject($data, $true)
Done`);
}

export function copyPicture(): void {
  powershell(`${CLIPBOARD}
[Windows.Forms.Clipboard]::SetImage((New-Object Drawing.Bitmap 3, 2))
Done`);
}

export function emptyClipboard(): void {
  powershell(`${CLIPBOARD}
[Windows.Forms.Clipboard]::Clear()
Done`);
}
