param([int]$X, [int]$Y, [int]$Width, [int]$Height, [string]$OutFile)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class UsagiCapture {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
}
'@
[UsagiCapture]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$bitmap = New-Object System.Drawing.Bitmap($Width, $Height)
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.CopyFromScreen($X, $Y, 0, 0, (New-Object System.Drawing.Size($Width, $Height)))
$graphics.Dispose()
$bitmap.Save($OutFile, [System.Drawing.Imaging.ImageFormat]::Png)
$bitmap.Dispose()
[ordered]@{ x = $X; y = $Y; width = $Width; height = $Height; outFile = $OutFile } | ConvertTo-Json -Compress
