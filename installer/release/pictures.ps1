# Puts many pictures into one. Used with `. pictures.ps1`.
Add-Type -AssemblyName System.Drawing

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
