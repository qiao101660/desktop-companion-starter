$ErrorActionPreference = 'SilentlyContinue'
$since = (Get-Date).AddDays(-3)
$logs = @(
  'Microsoft-Windows-TerminalServices-LocalSessionManager/Operational',
  'Microsoft-Windows-Kernel-Power/Thermal-Operational',
  'System'
)
$rows = @()
foreach ($log in $logs) {
  $filter = @{ LogName = $log; StartTime = $since }
  Get-WinEvent -FilterHashtable $filter -MaxEvents 3000 -ErrorAction SilentlyContinue |
    Where-Object { $_.Id -in 24, 25, 39, 40, 41, 42, 4800, 4801, 7001, 7002, 107, 109, 506, 507 } |
    ForEach-Object {
      $msg = ($_.Message -replace '\s+', ' ')
      $rows += [ordered]@{
        log = $log
        time = $_.TimeCreated.ToString('o')
        id = $_.Id
        provider = $_.ProviderName
        message = $msg.Substring(0, [Math]::Min(300, $msg.Length))
      }
    }
}
$rows | Sort-Object time | ConvertTo-Json -Depth 5
