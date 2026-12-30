# Takes pictures of real windows. Used with `. capture.ps1`.
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Capture -Name Native -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Area { public int Left, Top, Right, Bottom; }
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(
  IntPtr window, uint attribute, out Area area, int size);
[DllImport("user32.dll")] public static extern bool SetWindowPos(
  IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
'@

# Waits for the window of the process, and for its first animation, and saves it as a PNG file,
# with as many pixels around it as in $Margin.
function Save-Window([Diagnostics.Process]$Process, [string]$File, [int]$Margin = 0) {
  $limit = [DateTime]::UtcNow.AddSeconds(30)
  while ($Process.MainWindowHandle -eq 0) {
    if ($Process.HasExited) { throw "The program ended with $($Process.ExitCode), no picture $File" }
    if ([DateTime]::UtcNow -gt $limit) { throw "The program shows no window, no picture $File" }
    Start-Sleep -Milliseconds 50
    $Process.Refresh()
  }
  $window = $Process.MainWindowHandle
  # Above all others, near the top left; keeps the size and does not activate it.
  $null = [Capture.Native]::SetWindowPos($window, [IntPtr]-1, $Margin, $Margin, 0, 0, 0x11)
  Start-Sleep -Milliseconds 1000

  # What is visible of it, without the frame for resizing (DWMWA_EXTENDED_FRAME_BOUNDS).
  $area = New-Object Capture.Native+Area
  $failed = [Capture.Native]::DwmGetWindowAttribute($window, 9, [ref]$area, 16)
  if ($failed) { throw "No position of the window: $failed" }
  $size = [Drawing.Size]::new($area.Right - $area.Left + 2 * $Margin, $area.Bottom - $area.Top + 2 * $Margin)
  $picture = [Drawing.Bitmap]::new($size.Width, $size.Height)
  $graphics = [Drawing.Graphics]::FromImage($picture)
  try {
    $graphics.CopyFromScreen($area.Left - $Margin, $area.Top - $Margin, 0, 0, $size)
    $colors = foreach ($x in 1..19) { foreach ($y in 1..19) {
      $picture.GetPixel($size.Width * $x / 20, $size.Height * $y / 20).ToArgb()
    } }
    $picture.Save($File, [Drawing.Imaging.ImageFormat]::Png)
  } finally {
    $graphics.Dispose()
    $picture.Dispose()
  }
  if (($colors | Sort-Object -Unique).Count -lt 3) { throw "The picture $File is empty" }
}
