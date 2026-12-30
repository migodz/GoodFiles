// Asks Windows about the running application. Uses PowerShell, so that neither the product nor
// the tools need code for it. Nothing here moves the pointer or presses keys.
import { execFileSync } from "node:child_process";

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
'@
`;

function powershell(script: string): unknown {
  const encoded = Buffer.from(script, "utf16le").toString("base64");
  const output = execFileSync(
    "powershell.exe",
    // Encoded, so that no quoting rule can change the script.
    ["-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
    { encoding: "utf8", timeout: 60_000, windowsHide: true },
  );
  return JSON.parse(output);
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
  # Topmost; keeps position, size and focus.
  [void][Tests.Native]::SetWindowPos($window, [IntPtr](-1), 0, 0, 0, 0, 0x13)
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

/** Memory in MB that the application and the WebView2 processes it started do not share. */
export function privateMemory(pid: number): number {
  const bytes = powershell(`
$ErrorActionPreference = 'Stop'
$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
$ids = @(${pid})
for ($i = 0; $i -lt $ids.Count; $i++) {
  $ids += @($all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and $ids -notcontains $_.ProcessId } |
    ForEach-Object { $_.ProcessId })
}
(Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $ids -contains $_.IDProcess } |
  Measure-Object WorkingSetPrivate -Sum).Sum | ConvertTo-Json`);
  if (typeof bytes !== "number" || bytes <= 0) {
    throw new Error("Windows gives no memory figures; its performance counters may be off");
  }
  return bytes / 1024 / 1024;
}
