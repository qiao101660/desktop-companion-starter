$ErrorActionPreference = 'SilentlyContinue'
$since = (Get-Date).AddDays(-3)
$patterns = 'nvlddmkm|igfx|Display driver|显示驱动程序|4101|TDR|GPU|dxgkrnl|LiveKernelEvent|141'
$rows = @()
foreach ($log in 'System', 'Application') {
  Get-WinEvent -FilterHashtable @{ LogName = $log; StartTime = $since } -MaxEvents 5000 -ErrorAction SilentlyContinue |
    Where-Object { $_.ProviderName -match 'Display|nvlddmkm|igfx|Kernel-PnP|LiveKernelEvent|Dxgkrnl' -or $_.Message -match $patterns } |
    Select-Object -First 60 |
    ForEach-Object {
      $msg = ($_.Message -replace '\s+', ' ')
      $rows += [ordered]@{
        log = $log
        time = $_.TimeCreated.ToString('o')
        id = $_.Id
        provider = $_.ProviderName
        level = $_.LevelDisplayName
        message = $msg.Substring(0, [Math]::Min(600, $msg.Length))
      }
    }
}
$rows | ConvertTo-Json -Depth 5
