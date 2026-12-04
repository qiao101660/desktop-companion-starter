param([int]$Seconds = 20)
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class Fg {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  public static string Describe() {
    var h = GetForegroundWindow();
    uint pid; GetWindowThreadProcessId(h, out pid);
    var text = new StringBuilder(256); GetWindowTextW(h, text, 256);
    string name = "?";
    try { name = System.Diagnostics.Process.GetProcessById((int)pid).ProcessName; } catch {}
    return h.ToInt64() + " " + pid + " " + name + " | " + text.ToString();
  }
}
'@
for ($i = 0; $i -lt $Seconds; $i++) {
  "{0:HH:mm:ss} {1}" -f (Get-Date), [Fg]::Describe()
  Start-Sleep -Seconds 1
}
