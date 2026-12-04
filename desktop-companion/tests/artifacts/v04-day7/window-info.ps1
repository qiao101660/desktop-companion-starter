param([int]$ProcessId)
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public class UsagiWindow {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr param);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr param);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int count);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int count);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
  [DllImport("shcore.dll")] public static extern int GetProcessDpiAwareness(IntPtr process, out int awareness);
  [DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr handle);
  public static long HandleFor(int pid, string wanted) {
    long exact = 0;
    long largest = 0;
    long largestArea = -1;
    EnumWindows((hwnd, param) => {
      uint owner;
      GetWindowThreadProcessId(hwnd, out owner);
      if (owner == pid && IsWindowVisible(hwnd)) {
        var text = new StringBuilder(256);
        GetWindowTextW(hwnd, text, 256);
        if (text.ToString() == wanted) { exact = hwnd.ToInt64(); return false; }
        RECT r;
        GetWindowRect(hwnd, out r);
        long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
        if (area > largestArea) { largestArea = area; largest = hwnd.ToInt64(); }
      }
      return true;
    }, IntPtr.Zero);
    return exact != 0 ? exact : largest;
  }
}
'@
[UsagiWindow]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$handle = [UsagiWindow]::HandleFor($ProcessId, "Desktop Companion")
$script:found = [IntPtr]$handle
if ($script:found -eq [IntPtr]::Zero) {
  [ordered]@{ pid = $ProcessId; found = $false } | ConvertTo-Json -Compress
  exit 0
}
$rect = New-Object UsagiWindow+RECT
[UsagiWindow]::GetWindowRect($script:found, [ref]$rect) | Out-Null
$title = New-Object System.Text.StringBuilder 256
$class = New-Object System.Text.StringBuilder 256
[UsagiWindow]::GetWindowTextW($script:found, $title, 256) | Out-Null
[UsagiWindow]::GetClassNameW($script:found, $class, 256) | Out-Null
$process = [UsagiWindow]::OpenProcess(0x1000, $false, $ProcessId)
$awareness = -1
if ($process -ne [IntPtr]::Zero) {
  [UsagiWindow]::GetProcessDpiAwareness($process, [ref]$awareness) | Out-Null
  [UsagiWindow]::CloseHandle($process) | Out-Null
}
[ordered]@{
  pid = $ProcessId
  found = $true
  hwnd = $script:found.ToInt64()
  title = $title.ToString()
  className = $class.ToString()
  x = $rect.Left
  y = $rect.Top
  width = $rect.Right - $rect.Left
  height = $rect.Bottom - $rect.Top
  dpi = [UsagiWindow]::GetDpiForWindow($script:found)
  dpiAwareness = $awareness
} | ConvertTo-Json -Compress
