# Takes pictures of real windows, and puts many into one. Used with `. pictures.ps1`.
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

# Draws the pictures in rows of $Columns, each $Width pixels wide with its title below, into a
# JPEG file. Every item has a Title and either a Picture or a File.
function Save-Sheet([object[]]$Items, [int]$Columns, [int]$Width, [string]$File) {
  $line = 18
  $cells = foreach ($item in $Items) {
    $picture = $item.Picture ?? [Drawing.Image]::FromFile($item.File)
    @{ Title = $item.Title; Picture = $picture; Height = [int]($picture.Height * $Width / $picture.Width) }
  }
  $height = ($cells.Height | Measure-Object -Maximum).Maximum + $line
  $sheet = [Drawing.Bitmap]::new($Columns * $Width, [int][Math]::Ceiling($cells.Count / $Columns) * $height)
  $graphics = [Drawing.Graphics]::FromImage($sheet)
  $graphics.InterpolationMode = 'HighQualityBicubic'
  $graphics.Clear([Drawing.Color]::White)
  $font = [Drawing.Font]::new('Segoe UI', 8)
  for ($index = 0; $index -lt $cells.Count; $index++) {
    $cell = $cells[$index]
    $x = $index % $Columns * $Width
    $y = [int][Math]::Floor($index / $Columns) * $height
    $graphics.DrawImage($cell.Picture, [Drawing.Rectangle]::new($x, $y, $Width, $cell.Height))
    $graphics.DrawString($cell.Title, $font, [Drawing.Brushes]::Black, $x + 2, $y + $cell.Height)
    if (-not $Items[$index].Picture) { $cell.Picture.Dispose() }
  }
  $jpeg = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
  $options = [Drawing.Imaging.EncoderParameters]::new(1)
  $options.Param[0] = [Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality, [long]82)
  $sheet.Save($File, $jpeg, $options)
  $graphics.Dispose()
  $sheet.Dispose()
}

# Writes files into the log, for reviewers who can read it but not download artifacts:
#
#   sed -n 's/^.*picture <name> //p' <log> | base64 --decode > <name>
function Write-Pictures([string[]]$Files) {
  $total = ($Files | Get-Item | Measure-Object Length -Sum).Sum
  if ($total -gt 1.5MB) { throw "Too much for the log: $total bytes" }
  Write-Host '::group::Pictures in Base64'
  foreach ($file in $Files) {
    $name = Split-Path $file -Leaf
    $text = [Convert]::ToBase64String([IO.File]::ReadAllBytes($file))
    for ($start = 0; $start -lt $text.Length; $start += 6000) {
      Write-Host "picture $name $($text.Substring($start, [Math]::Min(6000, $text.Length - $start)))"
    }
  }
  Write-Host '::endgroup::'
}
