# Рисует значок программы: assets/icon/icon.png (256) и icon.ico (16-256).
# powershell -File assets\icon\make.ps1
Add-Type -AssemblyName System.Drawing
$folder = $PSScriptRoot

function Color([string]$hex) { [System.Drawing.ColorTranslator]::FromHtml($hex) }

function Draw([int]$size) {
    $image = New-Object System.Drawing.Bitmap $size, $size
    $g = [System.Drawing.Graphics]::FromImage($image)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.ScaleTransform($size / 256, $size / 256)
    $ink = Color '#1b0f11'

    # Красная плашка
    $plate = New-Object System.Drawing.Drawing2D.GraphicsPath
    foreach ($corner in @(@(4, 4, 180), @(156, 4, 270), @(156, 156, 0), @(4, 156, 90))) {
        $plate.AddArc($corner[0], $corner[1], 96, 96, $corner[2], 90)
    }
    $plate.CloseFigure()
    $g.FillPath((New-Object System.Drawing.SolidBrush (Color '#c91f37')), $plate)

    # Малый барабан
    $shell = New-Object System.Drawing.Drawing2D.GraphicsPath
    $shell.AddLine(48, 138, 48, 190)
    $shell.AddArc(48, 162, 160, 56, 180, -180)
    $shell.AddLine(208, 190, 208, 138)
    $shell.CloseFigure()
    $g.FillPath([System.Drawing.Brushes]::White, $shell)
    $edge = New-Object System.Drawing.Pen $ink, 11
    $edge.LineJoin = 'Round'
    $g.DrawPath($edge, $shell)
    $g.FillEllipse((New-Object System.Drawing.SolidBrush (Color '#fff7ee')), 48, 110, 160, 56)
    $g.DrawEllipse($edge, 48, 110, 160, 56)

    # Палочки: тёмная обводка, чтобы не терялись на красном
    foreach ($layer in @(@($ink, 27), @((Color '#ffe0a6'), 14))) {
        $stick = New-Object System.Drawing.Pen $layer[0], $layer[1]
        $stick.StartCap = 'Round'
        $stick.EndCap = 'Round'
        $g.DrawLine($stick, 46, 44, 146, 136)
        $g.DrawLine($stick, 210, 44, 110, 136)
    }
    $g.Dispose()
    $stream = New-Object System.IO.MemoryStream
    $image.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $image.Dispose()
    , $stream.ToArray()
}

$sizes = 16, 20, 24, 32, 48, 64, 128, 256
$pictures = foreach ($size in $sizes) { , (Draw $size) }
[System.IO.File]::WriteAllBytes("$folder\icon.png", $pictures[-1])

# Файл .ico: заголовок, по 16 байт на размер, потом сами PNG
$out = New-Object System.IO.BinaryWriter ([System.IO.File]::Create("$folder\icon.ico"))
$out.Write([uint16]0); $out.Write([uint16]1); $out.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256)
    $out.Write($side); $out.Write($side); $out.Write([uint16]0)
    $out.Write([uint16]1); $out.Write([uint16]32)
    $out.Write([uint32]$pictures[$i].Length); $out.Write([uint32]$offset)
    $offset += $pictures[$i].Length
}
foreach ($picture in $pictures) { $out.Write([byte[]]$picture) }
$out.Close()
