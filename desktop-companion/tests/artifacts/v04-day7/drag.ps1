param(
  [int]$FromX,
  [int]$FromY,
  [int]$ToX,
  [int]$ToY,
  [int]$Steps = 12,
  [int]$StepDelayMs = 40,
  [switch]$SkipActivate,
  [switch]$ActivateOnly
)
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class UsagiDrag {
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT point);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
}
'@
[UsagiDrag]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$down = 0x0002
$up = 0x0004
# The first click on an inactive window is spent activating it. Do that
# explicitly so the drag below is delivered as input rather than as activation.
[UsagiDrag]::SetCursorPos($FromX, $FromY) | Out-Null
Start-Sleep -Milliseconds 200
if (-not $SkipActivate) {
  [UsagiDrag]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 60
  [UsagiDrag]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 900
}
if ($ActivateOnly) {
  [ordered]@{ activated = $true; at = "$FromX,$FromY" } | ConvertTo-Json -Compress
  exit 0
}
[UsagiDrag]::SetCursorPos($FromX, $FromY) | Out-Null
Start-Sleep -Milliseconds 250
[UsagiDrag]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
for ($i = 1; $i -le $Steps; $i++) {
  $x = [int]($FromX + (($ToX - $FromX) * $i / $Steps))
  $y = [int]($FromY + (($ToY - $FromY) * $i / $Steps))
  [UsagiDrag]::SetCursorPos($x, $y) | Out-Null
  Start-Sleep -Milliseconds $StepDelayMs
}
[UsagiDrag]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
$cursor = New-Object UsagiDrag+POINT
[UsagiDrag]::GetCursorPos([ref]$cursor) | Out-Null
[ordered]@{ from = "$FromX,$FromY"; to = "$ToX,$ToY"; steps = $Steps; cursor = "$($cursor.X),$($cursor.Y)" } | ConvertTo-Json -Compress
