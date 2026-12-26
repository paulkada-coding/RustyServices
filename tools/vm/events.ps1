# Services and tasks that fail in every way of docs/events.md, and what the app would show of each (`rsvc-probe --records`), compared with
# what Windows wrote. Loaded by run.ps1, whose $folder and $script:failed it uses; by itself it does nothing. ONLY FOR A VIRTUAL MACHINE.

$history = 'Microsoft-Windows-TaskScheduler/Operational'
$carl = 'rsvctestcarl'
# The letters outside ASCII are written as numbers: this version of PowerShell would read them wrong.
$odd = "$([char]0xE8) & 'odd'"
# What each service does is in tools/probe/src/testbed.rs.
$behaviors = [ordered]@{ error = 'error'; own = 'own'; crash = 'crash'; silent = 'silent'; again = 'crash'; killed = 'normal'; ended = 'normal'; mate = 'crash'; password = 'normal'; right = 'normal' }

function Get-RecordsFile { "$folder\records.txt" }

function Test-Fact([string]$What, [bool]$IsTrue, $Found) {
    if ($IsTrue) { "ok      $What" } else { $script:failed++; "FAILED  ${What}: $Found" }
}

function Invoke-Sc { & sc.exe @args | Out-Null }

# What the app would show: the lines about each entry, by its name.
function Get-Records([string[]]$Entries) {
    $all = @{}; $name = $null
    # The names go through a file, so that no shell changes them.
    [IO.File]::WriteAllLines("$folder\entries.txt", $Entries)
    & "$folder\rsvc-probe.exe" --records "$folder\entries.txt" "$folder\said.txt"
    foreach ($line in [IO.File]::ReadAllLines("$folder\said.txt")) {
        if ($line.StartsWith('= ')) { $name = $line.Substring(2); $all[$name] = @() } else { $all[$name] += $line }
    }
    $all
}

# What Windows wrote about it.
function Get-WrittenOfService([string]$Name, [datetime]$After) {
    $display = (Get-Service $Name).DisplayName
    $bytes = -join ([Text.Encoding]::Unicode.GetBytes($Name) | ForEach-Object { '{0:X2}' -f $_ })
    Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Service Control Manager'; StartTime = $After; Level = 1, 2, 3 } -ErrorAction SilentlyContinue | ForEach-Object {
        $values = @($_.Properties | ForEach-Object { if ($_.Value -is [byte[]]) { [Text.Encoding]::Unicode.GetString($_.Value) } else { "$($_.Value)" } })
        $isBinary = $_.ToXml() -match "<Binary>$bytes"
        if ($isBinary -or $values -contains $Name -or $values -contains $display) { [pscustomobject]@{ Event = $_; Where = $(if ($isBinary) { 'binary' } else { 'values' }) } }
    }
}
function Get-WrittenOfTask([string]$Path, [datetime]$After) {
    Get-WinEvent -FilterHashtable @{ LogName = $history; StartTime = $After } -ErrorAction SilentlyContinue |
        Where-Object { ([xml]$_.ToXml()).Event.EventData.Data | Where-Object { $_.Name -eq 'TaskName' -and $_.'#text' -eq $Path } } |
        ForEach-Object { [pscustomobject]@{ Event = $_; Where = 'values' } }
}

# $Expected: for each problem, a pattern that one line has to match. A line is "times | what | why | crash | last time".
function Test-Entry([string]$Entry, [string[]]$Lines, $Written, [string[]]$Expected) {
    $Written = @($Written | Where-Object { $_ })
    "        ${Entry}: Windows wrote $(($Written | Sort-Object { $_.Event.RecordId } | ForEach-Object { "$($_.Event.Id) ($($_.Where))" }) -join ', ')"
    $problems = @($Lines | Where-Object { $_ -match '^\d+ \| ' })
    $missing = @($Expected | Where-Object { $pattern = $_; -not ($problems -match $pattern) })
    $times = @($Written | ForEach-Object { $_.Event.TimeCreated.ToString('yyyy-MM-dd HH:mm') })
    $isTimed = -not @($problems | Where-Object { $times -notcontains ($_ -replace '^.*\| ') }).Count
    $isRight = -not $missing.Count -and $problems.Count -eq $Expected.Count
    Test-Fact "$Entry" $isRight "the app says '$($Lines -join "' and '")', and not $($Expected -join ' and ')"
    Test-Fact '  at the time of Windows' $isTimed ($problems -join "' and '")
    if (-not $isRight) { $Written | ForEach-Object { "        $($_.Event.ToXml())" } }
}

function Add-FailingServices {
    $program = "`"$folder\rsvc-probe.exe`" --service"
    foreach ($name in $behaviors.Keys) { New-Service "rsvc-test-ev-$name" "$program $($behaviors[$name])" -StartupType Manual -DisplayName "RSVC events: $name" | Out-Null }
    New-Service 'rsvc-test-ev-nofile' "$folder\none.exe" -StartupType Manual -DisplayName "RSVC events: no file $odd" | Out-Null
    New-Service 'rsvc-test-ev-needs' "$program normal" -StartupType Manual -DisplayName 'RSVC events: needs' -DependsOn 'rsvc-test-ev-nofile' | Out-Null
    # In a folder of its own: the others crash with the same program.
    New-Item -ItemType Directory -Force "$folder\killed" | Out-Null
    Copy-Item "$folder\rsvc-probe.exe" "$folder\killed"
    Invoke-Sc config 'rsvc-test-ev-killed' 'binPath=' "$folder\killed\rsvc-probe.exe --service normal"
    # Started again once by Windows.
    Invoke-Sc failure 'rsvc-test-ev-again' 'reset=' 600 'actions=' 'restart/2000//0'
    $password = 'Aa1' + [guid]::NewGuid().ToString('N')
    New-LocalUser $carl -Password (ConvertTo-SecureString $password -AsPlainText -Force) | Out-Null
    # Windows does not check them now, and does not give the right by itself.
    Invoke-Sc config 'rsvc-test-ev-password' 'obj=' ".\$carl" 'password=' 'wrong'
    Invoke-Sc config 'rsvc-test-ev-right' 'obj=' ".\$carl" 'password=' $password
}

function Wait-Written([string]$Name, [datetime]$After, [int]$Count = 1) {
    foreach ($attempt in 1..60) { if (@(Get-WrittenOfService $Name $After).Count -ge $Count) { break }; Start-Sleep 1 }
}

# The number of its process.
function Start-ToBeEnded([string]$Name) {
    Invoke-Sc start "rsvc-test-ev-$Name"
    Start-Sleep 2
    (Get-CimInstance Win32_Service -Filter "Name='rsvc-test-ev-$Name'").ProcessId
}

function Test-FailingServices {
    $begin = Get-Date
    Add-FailingServices
    $all = 'error', 'own', 'crash', 'silent', 'again', 'killed', 'password', 'right', 'nofile', 'needs', 'ended', 'mate'
    foreach ($name in $all | Where-Object { $_ -notin 'killed', 'ended', 'mate' }) { Invoke-Sc start "rsvc-test-ev-$name"; Wait-Written "rsvc-test-ev-$name" $begin $(if ($name -eq 'again') { 2 } else { 1 }) }
    # Ended by somebody, while a program with the same name in another folder crashes: that is not its reason.
    New-Item -ItemType Directory -Force "$folder\other" | Out-Null
    Copy-Item "$folder\rsvc-probe.exe" "$folder\other"
    $id = Start-ToBeEnded 'killed'
    Start-Process "$folder\other\rsvc-probe.exe" '--crash' -WindowStyle Hidden -Wait
    Stop-Process -Id $id -Force
    Wait-Written 'rsvc-test-ev-killed' $begin
    # Two services with the same program: one crashes, and the other is ended by somebody just after, and then just before.
    Start-Sleep 20
    $id = Start-ToBeEnded 'ended'
    Invoke-Sc start 'rsvc-test-ev-mate'
    Wait-Written 'rsvc-test-ev-mate' $begin
    Start-Sleep 2
    Stop-Process -Id $id -Force
    Wait-Written 'rsvc-test-ev-ended' $begin
    Start-Sleep 20
    $id = Start-ToBeEnded 'ended'
    Stop-Process -Id $id -Force
    Wait-Written 'rsvc-test-ev-ended' $begin 2
    Invoke-Sc start 'rsvc-test-ev-mate'
    Wait-Written 'rsvc-test-ev-mate' $begin 2
    Start-Sleep 10

    $crashes = @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000; StartTime = $begin } -ErrorAction SilentlyContinue)
    # The order of the two logs decides which crash explains which stop.
    foreach ($crash in $crashes | Sort-Object TimeCreated) { "        crash at $($crash.TimeCreated.ToString('HH:mm:ss.fff')): $(@($crash.Properties | ForEach-Object { $_.Value })[10])" }
    foreach ($name in 'crash', 'again', 'killed', 'ended', 'mate') { Get-WrittenOfService "rsvc-test-ev-$name" $begin | Sort-Object { $_.Event.RecordId } | ForEach-Object { "        $name stopped at $($_.Event.TimeCreated.ToString('HH:mm:ss.fff')): $($_.Event.Id)" } }
    $records = Get-Records ($all | ForEach-Object { "service:rsvc-test-ev-$_" })
    $byItself, $crashed = '^1 \| Stopped by itself, unexpectedly', '\| [^|]*\(0xC0000005\) \| [^|]+$'
    $expected = @{
        error = '^1 \| Stopped with an error \| [^|]*\(error 13\) \|'
        own = '^1 \| Stopped with an error \| The service reported \(error 42\) \|'
        crash = "$byItself \| $crashed"
        silent = '^1 \| Did not start \| [^|]*\(error 1053\) \|'
        again = "^2 \| Stopped by itself, unexpectedly \| $crashed"
        killed = "$byItself \| \| \| [^|]+$"
        ended = '^2 \| Stopped by itself, unexpectedly \| \| \| [^|]+$'
        mate = "^2 \| Stopped by itself, unexpectedly \| $crashed"
        password = "^1 \| Did not start: Windows could not sign in as .*$carl.* with the password"
        right = "^1 \| Did not start: .*$carl.* does not have the right"
        # Once by itself, and once for the service that needs it.
        nofile = '^2 \| Did not start \| [^|]*\(error 2\) \|'
        needs = "^1 \| Did not start, because it needs .*no file $([regex]::Escape($odd))"
    }
    foreach ($name in $all) {
        $written = Get-WrittenOfService "rsvc-test-ev-$name" $begin
        Test-Entry "service:rsvc-test-ev-$name" $records["service:rsvc-test-ev-$name"] $written $expected[$name]
    }
    Test-Fact 'the crash of the other program was written too' ([bool]($crashes | Where-Object { $_.ToXml() -match 'rsvc-test\\other\\rsvc-probe' })) "$($crashes.Count) crashes"
}

function Set-History([bool]$On) { & wevtutil.exe sl $history "/e:$("$On".ToLower())" '/q:true' }

function Add-FailingTask([string]$Name, [string]$Program, [string]$Arguments, [timespan]$Limit = '01:00:00') {
    $action = if ($Arguments) { New-ScheduledTaskAction -Execute $Program -Argument $Arguments } else { New-ScheduledTaskAction -Execute $Program }
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit $Limit -MultipleInstances IgnoreNew -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
    $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount
    Register-ScheduledTask -TaskPath '\rsvc-test\' -TaskName $Name -Action $action -Settings $settings -Principal $principal | Out-Null
}
function Start-Failing([string]$Name) { Start-ScheduledTask -TaskPath '\rsvc-test\' -TaskName $Name -ErrorAction SilentlyContinue }
function Get-LogSetting([string]$Name) { ((& wevtutil.exe gl $history) -match "^\s*${Name}: " | Select-Object -First 1) -replace '^[^:]*: ' }

function Test-FailingTasks {
    $script:oldHistory = (Get-LogSetting 'enabled') -eq 'true'
    "        the history was $(if ($script:oldHistory) { 'on' } else { 'off' })"
    $cmd = "$env:SystemRoot\System32\cmd.exe"
    Add-FailingTask 'ev-small' $cmd '/c exit 3'
    Add-FailingTask 'ev-large' $cmd '/c exit -1073741819'
    Add-FailingTask 'ev-good' $cmd '/c exit 0'
    Add-FailingTask 'ev-nofile' 'C:\rsvc-none.exe'
    Add-FailingTask 'ev-long' "$env:SystemRoot\System32\PING.EXE" '-n 300 127.0.0.1' '00:01:00'
    Add-FailingTask 'ev-twice' "$env:SystemRoot\System32\PING.EXE" '-n 300 127.0.0.1'
    Add-FailingTask "ev $odd" $cmd '/c exit 3'

    Set-History $false
    & wevtutil.exe cl $history
    Start-Failing 'ev-small'; Start-Sleep 5
    $lines = (Get-Records 'task:\rsvc-test\ev-small')['task:\rsvc-test\ev-small']
    Test-Fact 'the history is off: it is said' (($lines -join ' ') -match '^off' -and -not ($lines -match '^\d')) ($lines -join "' and '")

    Set-History $true
    Start-Sleep 2
    $begin = Get-Date
    foreach ($name in 'ev-small', 'ev-large', 'ev-good', 'ev-nofile', 'ev-long', 'ev-twice', "ev $odd") { Start-Failing $name }
    Start-Sleep 5
    Start-Failing 'ev-twice'
    Start-Sleep 5
    Stop-ScheduledTask -TaskPath '\rsvc-test\' -TaskName 'ev-twice'
    # Windows looks at the limit now and then.
    foreach ($attempt in 1..60) { if ((Get-ScheduledTask -TaskPath '\rsvc-test\' -TaskName 'ev-long').State -ne 'Running') { break }; Start-Sleep 3 }
    Start-Sleep 5
    $expected = [ordered]@{
        'ev-small' = , '^1 \| Ended with an error \| [^|]*\(error 3\) \|'
        'ev-large' = , '^1 \| Ended with an error \| [^|]*\(0xC0000005\) \|'
        'ev-good' = @()
        'ev-nofile' = , '^1 \| Did not start \| [^|]*(\(error 2\)|\(0x80070002\)) \|'
        'ev-long' = , '^1 \| Stopped by Windows: it ran longer than its limit \|'
        'ev-twice' = '^1 \| Did not start again, because it was already running \|', '^1 \| Stopped (on request of|before its end)'
        "ev $odd" = , '^1 \| Ended with an error \| [^|]*\(error 3\) \|'
    }
    $entries = @($expected.Keys | ForEach-Object { "task:\rsvc-test\$_" })
    $records = Get-Records $entries
    foreach ($name in $expected.Keys) {
        Test-Entry "task:\rsvc-test\$name" $records["task:\rsvc-test\$name"] (Get-WrittenOfTask "\rsvc-test\$name" $begin) $expected[$name]
    }

    "        Windows says that the last result of ev-small is $((Get-ScheduledTaskInfo -TaskPath '\rsvc-test\' -TaskName 'ev-small').LastTaskResult)"

    # Kept for a user without administrator rights, who has to see the same.
    $services = @((Get-Service 'rsvc-test-ev-*').Name | ForEach-Object { "service:$_" })
    [void](Get-Records ($services + $entries))
    Copy-Item "$folder\said.txt" (Get-RecordsFile)

    $one = 'task:\rsvc-test\ev-small'
    $access = Get-LogSetting 'channelAccess'
    & wevtutil.exe sl $history '/ca:O:BAG:SYD:(A;;0xf0007;;;SY)'
    $lines = (Get-Records $one)[$one]
    & wevtutil.exe sl $history "/ca:$access"
    Test-Fact 'the history cannot be read: it is said' ("$lines" -match '^error Denied') ($lines -join "' and '")

    Set-History $false
    $lines = (Get-Records $one)[$one]
    Set-History $true
    Test-Fact 'turned off afterwards: what was written before is there' ("$lines" -match '^off, last \d{4}-' -and ($lines -match '^1 \| Ended with an error').Count -eq 1) ($lines -join "' and '")
}

# At the end, because nothing is left.
function Test-ClearedHistory {
    $one = 'task:\rsvc-test\ev-small'
    & wevtutil.exe cl $history
    $lines = (Get-Records $one)[$one]
    Test-Fact 'the history was cleared: no problem, and not since before' (-not ($lines -match '^\d+ \| ')) ($lines -join "' and '")
}

# The tasks go away with the others.
function Remove-FailingEntries {
    foreach ($service in @(Get-Service 'rsvc-test-ev-*' -ErrorAction SilentlyContinue)) {
        Invoke-Sc stop $service.Name
        Invoke-Sc delete $service.Name
    }
    if ($null -ne $script:oldHistory) { Set-History $script:oldHistory }
    if (Get-LocalUser $carl -ErrorAction SilentlyContinue) { Remove-LocalUser $carl }
}
