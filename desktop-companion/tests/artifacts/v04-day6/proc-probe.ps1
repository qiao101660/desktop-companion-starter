param([string]$Profile = '', [int]$Port = 0, [int]$ParentPid = 0)
$procs = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue
if ($Profile) { $procs = $procs | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($Profile) } }
if ($Port -gt 0) { $procs = $procs | Where-Object { $_.CommandLine -and $_.CommandLine.Contains("remote-debugging-port=$Port") } }
if ($ParentPid -gt 0) {
  $browsers = $procs | Where-Object { $_.ParentProcessId -eq $ParentPid }
  $browserIds = @($browsers | Select-Object -ExpandProperty ProcessId)
  $procs = $procs | Where-Object { $_.ParentProcessId -eq $ParentPid -or $browserIds -contains $_.ParentProcessId }
}
$rows = @()
foreach ($proc in $procs) {
  $cmd = $proc.CommandLine
  $type = 'browser'
  if ($cmd.Contains('--type=gpu-process')) { $type = 'gpu' }
  if ($cmd.Contains('--type=renderer')) { $type = 'renderer' }
  if ($cmd.Contains('--type=utility')) { $type = 'utility' }
  $rows += [ordered]@{
    pid = $proc.ProcessId
    type = $type
    noSandbox = $cmd.Contains('--no-sandbox')
    browserArgs = if ($type -eq 'browser') { $cmd } else { $null }
  }
}
$rows | ConvertTo-Json -Depth 4
