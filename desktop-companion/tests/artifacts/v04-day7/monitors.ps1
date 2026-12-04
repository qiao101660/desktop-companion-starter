Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class Mon {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("shcore.dll")] public static extern int GetDpiForMonitor(IntPtr h, int t, out uint x, out uint y);
  [DllImport("user32.dll")] public static extern IntPtr MonitorFromPoint(POINT p, uint f);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
}
"@
[Mon]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Screen]::AllScreens | ForEach-Object {
  $p = New-Object Mon+POINT; $p.X=$_.Bounds.X; $p.Y=$_.Bounds.Y
  $h=[Mon]::MonitorFromPoint($p,2); $dx=0; $dy=0
  [Mon]::GetDpiForMonitor($h,0,[ref]$dx,[ref]$dy) | Out-Null
  [pscustomobject]@{device=$_.DeviceName; primary=$_.Primary; x=$_.Bounds.X; y=$_.Bounds.Y; w=$_.Bounds.Width; h=$_.Bounds.Height; work="$($_.WorkingArea.X),$($_.WorkingArea.Y),$($_.WorkingArea.Width),$($_.WorkingArea.Height)"; dpiX=$dx; dpiY=$dy}
} | ConvertTo-Json -Depth 4
