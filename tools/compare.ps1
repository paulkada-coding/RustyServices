# Compares what the app lists with what Windows itself reports to the same user. It only reads.
#
#   cargo build -p rsvc-probe
#   powershell -ExecutionPolicy Bypass -File tools\compare.ps1
param([string]$Probe = "$PSScriptRoot\..\target\debug\rsvc-probe.exe")
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8

function Compare-Lists([string]$Kind, $Ours, $Windows, [scriptblock]$SameState) {
    $missing = @($Windows.Keys | Where-Object { -not $Ours.ContainsKey($_) })
    $extra = @($Ours.Keys | Where-Object { -not $Windows.ContainsKey($_) })
    $different = @($Windows.Keys | Where-Object { $Ours.ContainsKey($_) -and -not (& $SameState $Ours[$_] $Windows[$_]) })
    "${Kind}: app $($Ours.Count), Windows $($Windows.Count), missing $($missing.Count), extra $($extra.Count), different state $($different.Count)"
    $missing | ForEach-Object { "  missing: $_" }
    $extra | ForEach-Object { "  extra: $_" }
    $different | ForEach-Object { "  different: $_  app '$($Ours[$_] -join ', ')', Windows '$($Windows[$_] -join ', ')'" }
}

$services = @{}; $tasks = @{}
& $Probe --entries | ForEach-Object {
    $kind, $id, $state, $starts = $_ -split "`t"
    if ($kind -eq 'Service') { $services[$id] = @($state, $starts) } else { $tasks[$id] = @($state, $starts) }
}
$windowsServices = @{}
Get-CimInstance Win32_Service | ForEach-Object { $windowsServices[$_.Name] = @($_.State, $_.StartMode) }
$windowsTasks = @{}
Get-ScheduledTask | ForEach-Object { $windowsTasks[$_.TaskPath + $_.TaskName] = @([string]$_.State) }

# "Failed" is our own word for a stopped service or a waiting task whose last run went wrong.
Compare-Lists 'Services' $services $windowsServices {
    param($ours, $theirs)
    $state = $ours[0] -replace 'Failed', 'Stopped'
    $start = $ours[1] -replace ' \(.*' -replace 'Automatic', 'Auto'
    $state -eq $theirs[0] -and ($start -eq $theirs[1] -or $start -eq 'Denied')
}
Compare-Lists 'Tasks' $tasks $windowsTasks {
    param($ours, $theirs)
    ($ours[0] -replace 'Failed', 'Ready') -eq $theirs[0]
}
$unreadable = @(@($services.Values) + @($tasks.Values) | Where-Object { ($_ -join ' ') -match 'Denied|Failed\(' })
"Shown as unreadable: $($unreadable.Count)"
"Starts of the tasks:"
$tasks.Values | Group-Object { $_[1] } | Sort-Object Count -Descending | ForEach-Object { "  {0,4} {1}" -f $_.Count, $_.Name }
