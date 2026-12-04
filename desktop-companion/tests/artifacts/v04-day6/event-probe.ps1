$ErrorActionPreference = 'SilentlyContinue'
$since = (Get-Date).AddDays(-3)
$out = [ordered]@{}
$out.defender = [ordered]@{
  status = (Get-MpComputerStatus | Select-Object AMServiceEnabled, AntivirusEnabled, RealTimeProtectionEnabled, AntivirusSignatureVersion | ConvertTo-Json -Compress)
  products = (Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct | Select-Object displayName, productState | ConvertTo-Json -Compress)
}
function Select-Events($log, $match, $count = 20) {
  Get-WinEvent -FilterHashtable @{ LogName = $log; StartTime = $since } -MaxEvents 4000 -ErrorAction SilentlyContinue |
    Where-Object { $_.Message -match $match } |
    Select-Object -First $count |
    ForEach-Object {
      [ordered]@{
        time = $_.TimeCreated.ToString('o')
        id = $_.Id
        provider = $_.ProviderName
        level = $_.LevelDisplayName
        message = ($_.Message -replace '\s+', ' ').Substring(0, [Math]::Min(700, ($_.Message -replace '\s+', ' ').Length))
      }
    }
}
$out.application = Select-Events 'Application' 'msedgewebview2|desktop-companion|crashpad|Desktop Companion'
$out.system = Select-Events 'System' 'msedgewebview2|desktop-companion'
$out.appModel = Select-Events 'Microsoft-Windows-AppModel-Runtime/Admin' 'AppContainer|container|sandbox|msedge'
$out.codeIntegrity = Select-Events 'Microsoft-Windows-CodeIntegrity/Operational' 'msedge|webview|block'
$out.defenderEvents = Select-Events 'Microsoft-Windows-Windows Defender/Operational' 'msedge|webview|sandbox|AppContainer'
$out | ConvertTo-Json -Depth 6
