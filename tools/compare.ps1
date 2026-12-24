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

$services = @{}; $tasks = @{}; $details = @{}
& $Probe --entries | ForEach-Object {
    $kind, $id, $state, $starts, $more = $_ -split "`t"
    $details["$kind $id"] = $more
    if ($kind -eq 'Service') { $services[$id] = @($state, $starts) } else { $tasks[$id] = @($state, $starts) }
}
$windowsServices = @{}
Get-CimInstance Win32_Service | ForEach-Object { $windowsServices[$_.Name] = @($_.State, $_.StartMode) }
$windowsTasks = @{}
$scheduled = Get-ScheduledTask
$scheduled | ForEach-Object { $windowsTasks[$_.TaskPath + $_.TaskName] = @([string]$_.State) }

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

# What services need, and what tasks do.
$same = 0; $different = @()
Get-Service | ForEach-Object {
    $ours = $details["Service $($_.Name)"]
    if ($null -eq $ours -or $ours -eq 'Denied') { return }
    $theirs = (@($_.ServicesDependedOn | ForEach-Object { $_.Name }) | Sort-Object -Unique) -join ';'
    $ours = (@($ours -split ';' | Where-Object { $_ }) | Sort-Object -Unique) -join ';'
    # For the copies made for a user Windows says nothing: the app reads their template.
    if (-not $theirs -and $_.Name -match '_[0-9a-f]+$') { $theirs = $ours }
    if ($ours -eq $theirs) { $same++ } else { $different += "  $($_.Name): app '$ours', Windows '$theirs'" }
}
"Needs of the services: same $same, different $($different.Count)"; $different
$same = 0; $different = @()
$scheduled | ForEach-Object {
    $ours = $details["Task $($_.TaskPath)$($_.TaskName)"]
    if ($null -eq $ours) { return }
    $theirs = @($_.Actions | ForEach-Object {
        if ($_.ClassId) { "Component of Windows or of a program: $($_.ClassId)" } else { "$($_.Execute) $($_.Arguments)".Trim() }
    }) -join ';'
    if ($ours -eq $theirs) { $same++ } else { $different += "  $($_.TaskName): app '$ours', Windows '$theirs'" }
}
"Actions of the tasks: same $same, different $($different.Count)"; $different

# Which services stop together with another one. The app works it out; Windows is asked with a call that only reads.
$same = 0; $different = @(); $plans = @{}; $silent = 0
& $Probe --plans | ForEach-Object { $kind, $id, $rest = $_ -split "`t"; $plans["$kind $id"] = $rest }
Get-Service | ForEach-Object {
    $plan = $plans["Service $($_.Name)"]
    if ($null -eq $plan) { return }
    # Windows does not answer about some of its own services.
    $answer = $_.DependentServices
    if ($null -eq $answer) { $silent++; return }
    # It also names drivers and the templates of the services for each user, which are not in the list.
    $theirs = (@($answer | ForEach-Object { $_.Name } | Where-Object { $services.ContainsKey($_) }) | Sort-Object -Unique) -join ';'
    $ours = (@($plan[2] -split ';' | Where-Object { $_ }) | Sort-Object -Unique) -join ';'
    if ($ours -eq $theirs) { $same++ } else { $different += "  $($_.Name): app '$ours', Windows '$theirs'" }
}
"Services that depend on others: same $same, different $($different.Count), not said by Windows $silent"; $different
"Changes offered: $(@($plans.Values | Where-Object { $_[0] }).Count) entries of $($plans.Count)"
"Changes refused, by reason:"
$plans.Values | Where-Object { $_[1] } | Group-Object { $_[1] -replace '“.*?”', '“...”' } | Sort-Object Count -Descending | ForEach-Object { "  {0,4} {1}" -f $_.Count, $_.Name }

# Memory: the counter called "Working Set - Private", which is also what Task Manager shows. The two reads are not at
# the same instant, so small differences are normal.
$ours = @{}
& $Probe --processes | ForEach-Object { $id, $memory = $_ -split "`t"; $ours[[int]$id] = [double]$memory }
$rows = Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $_.IDProcess -and $ours.ContainsKey([int]$_.IDProcess) } | ForEach-Object {
    $mine = $ours[[int]$_.IDProcess]; $theirs = [double]$_.WorkingSetPrivate
    [pscustomobject]@{ Name = $_.Name; Mine = $mine; Theirs = $theirs; Off = [math]::Abs($mine - $theirs) }
}
$close = @($rows | Where-Object { $_.Off -le [math]::Max(1MB, $_.Theirs * 0.05) })
"Memory of $($rows.Count) processes: $(@($rows | Where-Object { $_.Off -eq 0 }).Count) identical, $($close.Count) within 1 MB or 5%"
$rows | Sort-Object Off -Descending | Select-Object -First 3 | ForEach-Object { "  most different: {0}, app {1:n1} MB, Windows {2:n1} MB" -f $_.Name, ($_.Mine / 1MB), ($_.Theirs / 1MB) }

# Origin: every file that made an entry count as "Windows" must be signed as a part of Windows for PowerShell too.
$files = & $Probe --origins | Where-Object { $_ -like "Windows`t*" } | ForEach-Object { ($_ -split "`t")[2] } | Sort-Object -Unique
$bad = @($files | Where-Object {
    $signature = Get-AuthenticodeSignature -LiteralPath $_
    -not ($signature.Status -eq 'Valid' -and $signature.IsOSBinary)
})
"Files of the entries called Windows: $($files.Count), not confirmed $($bad.Count)"
$bad | ForEach-Object { "  $_" }
