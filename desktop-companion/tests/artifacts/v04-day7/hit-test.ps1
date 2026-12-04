param([int]$ProcessId, [int]$X, [int]$Y)
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class UsagiHit {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr param);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr param);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);

  public static long HandleFor(int pid) {
    long found = 0;
    EnumWindows((hwnd, param) => {
      uint owner;
      GetWindowThreadProcessId(hwnd, out owner);
      if (owner == pid && IsWindowVisible(hwnd)) { found = hwnd.ToInt64(); return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }

  public static int Probe(long handle, int x, int y) {
    if (handle == 0) return -99;
    ushort ux = (ushort)x;
    ushort uy = (ushort)y;
    long packed = ((long)uy << 16) | ux;
    return (int)SendMessage(new IntPtr(handle), 0x0084, IntPtr.Zero, new IntPtr(packed));
  }
}
'@
[UsagiHit]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$handle = [UsagiHit]::HandleFor($ProcessId)
[ordered]@{
  pid = $ProcessId
  hwnd = $handle
  x = $X
  y = $Y
  result = [UsagiHit]::Probe($handle, $X, $Y)
} | ConvertTo-Json -Compress
