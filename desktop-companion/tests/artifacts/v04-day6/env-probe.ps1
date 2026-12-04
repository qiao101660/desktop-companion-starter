$ErrorActionPreference = 'SilentlyContinue'
$out = [ordered]@{}
$os = Get-CimInstance Win32_OperatingSystem
$out.os = [ordered]@{ caption = $os.Caption; version = $os.Version; build = $os.BuildNumber }
$out.identity = [ordered]@{
  user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
  elevated = (New-Object System.Security.Principal.WindowsPrincipal([System.Security.Principal.WindowsIdentity]::GetCurrent())).IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
  sessionId = (Get-Process -Id $PID).SessionId
}
$out.webview2 = @()
foreach ($key in @(
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
  'HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
  'HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}')) {
  $item = Get-ItemProperty -Path $key
  if ($item -and $item.pv) { $out.webview2 += [ordered]@{ source = $key; version = $item.pv } }
}
$out.webview2Dirs = @()
foreach ($root in @("${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application", "$env:ProgramFiles\Microsoft\EdgeWebView\Application", "$env:LOCALAPPDATA\Microsoft\EdgeWebView\Application")) {
  if (Test-Path -LiteralPath $root) {
    Get-ChildItem -LiteralPath $root -Directory | Where-Object { $_.Name -match '^\d+\.' } | ForEach-Object {
      $out.webview2Dirs += [ordered]@{ root = $root; version = $_.Name; modified = $_.LastWriteTime.ToString('o') }
    }
  }
}
$out.edge = @()
foreach ($p in @("$env:ProgramFiles(x86)\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe")) {
  if (Test-Path -LiteralPath $p) { $out.edge += [ordered]@{ path = $p; version = (Get-Item -LiteralPath $p).VersionInfo.ProductVersion } }
}
$out.gpu = Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion, DriverDate, Status, PNPDeviceID
$out.monitors = Get-CimInstance Win32_DesktopMonitor | Select-Object Name, ScreenWidth, ScreenHeight, PNPDeviceID
$out.policies = [ordered]@{}
foreach ($key in @(
  'HKLM:\SOFTWARE\Policies\Microsoft\Edge',
  'HKLM:\SOFTWARE\Policies\Microsoft\EdgeUpdate',
  'HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender',
  'HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender\Policy Manager',
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System')) {
  if (Test-Path -LiteralPath $key) {
    $out.policies[$key] = (Get-ItemProperty -Path $key | Select-Object * -ExcludeProperty PS* | ConvertTo-Json -Compress)
  }
}
$out.asr = (Get-MpPreference).AttackSurfaceReductionRules_Ids
$out.asrActions = (Get-MpPreference).AttackSurfaceReductionRules_Actions
$out.processes = @(Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Select-Object Id, StartTime | Sort-Object StartTime -Descending | Select-Object -First 10)
$out.appContainerProfiles = Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\AppContainer\Storage' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty PSChildName
$out | ConvertTo-Json -Depth 8
