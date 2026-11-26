# Idle-RAM measurement: xin.exe + its WebView2 (msedgewebview2) child processes.
# Usage: launch the app, leave it idle >=20s, then run this script.
$procs = Get-CimInstance Win32_Process | Where-Object {
  $_.Name -eq 'xin.exe' -or
  ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -match 'com\.xin\.notes')
}
if (-not $procs) { Write-Output 'NO_MATCHING_PROCESS'; exit 1 }
$rows = foreach ($p in $procs) {
  $cl = $p.CommandLine
  $role = 'webview2'
  if ($p.Name -eq 'xin.exe') { $role = 'shell' }
  elseif ($cl -match '--type=([^ ]+)') { $role = 'webview2:' + $Matches[1] }
  [pscustomobject]@{
    PID = $p.ProcessId
    Role = $role
    WS_MB = [math]::Round($p.WorkingSetSize / 1MB, 1)
    Priv_MB = [math]::Round($p.PrivatePageCount / 1MB, 1)
  }
}
$rows | Format-Table -AutoSize | Out-String | Write-Output
$ws = ($rows | Measure-Object WS_MB -Sum).Sum
$pv = ($rows | Measure-Object Priv_MB -Sum).Sum
Write-Output ("TOTAL working-set = {0:N1} MB ; private = {1:N1} MB ; processes = {2}" -f $ws, $pv, $rows.Count)