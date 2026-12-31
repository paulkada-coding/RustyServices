# The tab "Event logs" (docs/events.md, "Tests"): what it reads, filters, saves and keeps, compared with Get-WinEvent, wevtutil
# and the Event Viewer. Loaded by run.ps1, window.ps1 and windows\hand-logs.ps1; by itself it does nothing. Test-Logs also uses
# events.ps1 and what run.ps1 made with it. ONLY FOR A VIRTUAL MACHINE.
#
# The app is asked through `rsvc-probe --logs` and `--vm-logs` (tools/probe/src/logs.rs and vm_logs.rs). The letters outside
# ASCII are written as numbers: this version of PowerShell would read them wrong.

$logsWork = "$env:ProgramData\rsvc-test\logs"
$logsProbe = "$env:ProgramData\rsvc-test\rsvc-probe.exe"
$logsViewer = "$env:LOCALAPPDATA\Microsoft\Event Viewer"

# ---- Asking the app

function Invoke-Probe([string[]]$Arguments, [int]$Seconds = 120) {
    New-Item -ItemType Directory -Force $logsWork | Out-Null
    $quoted = ($Arguments | ForEach-Object { "`"$_`"" }) -join ' '
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process $logsProbe $quoted -PassThru -NoNewWindow -RedirectStandardOutput "$logsWork\out.txt" -RedirectStandardError "$logsWork\err.txt"
    $null = $process.Handle # or the exit code is lost
    $isInTime = $process.WaitForExit($Seconds * 1000)
    if (-not $isInTime) { $process.Kill(); $process.WaitForExit() }
    [pscustomobject]@{
        Code = $process.ExitCode; InTime = $isInTime; Seconds = $watch.Elapsed.TotalSeconds
        Lines = @([IO.File]::ReadAllLines("$logsWork\out.txt")); Errors = [IO.File]::ReadAllText("$logsWork\err.txt")
    }
}

# A request of --vm-logs. .Problem is empty if it could be done.
function Invoke-Logs([string[]]$Lines, [int]$Seconds = 120) {
    New-Item -ItemType Directory -Force $logsWork | Out-Null
    Remove-Item "$logsWork\answer.txt" -ErrorAction SilentlyContinue
    [IO.File]::WriteAllLines("$logsWork\request.txt", $Lines)
    $run = Invoke-Probe '--vm-logs', "$logsWork\request.txt", "$logsWork\answer.txt" $Seconds
    $said = @()
    if (Test-Path "$logsWork\answer.txt") { $said = @([IO.File]::ReadAllLines("$logsWork\answer.txt")) }
    $problem = $said | Where-Object { $_ -like "error`t*" } | Select-Object -First 1
    if (-not $run.InTime) { $problem = "it did not end in $Seconds s" }
    elseif ($run.Code -ne 0) { $problem = "it ended with $($run.Code): $($run.Errors)" }
    [pscustomobject]@{ Code = $run.Code; InTime = $run.InTime; Seconds = $run.Seconds; Lines = $said; Problem = $problem }
}

# The numbers of the lines of an answer.
function Get-Numbers([string[]]$Lines) { $Lines | Where-Object { $_ -like "line`t*" } | ForEach-Object { [uint64]$_.Substring(5) } }

# The whole events of an answer with full=yes.
function Read-Events([string[]]$Lines) {
    $found = [ordered]@{}
    foreach ($line in $Lines) {
        $parts = $line.Split("`t")
        if ($parts[0] -eq 'event') {
            $found[$parts[1]] = [pscustomobject]@{ Number = $parts[1]; Log = $parts[2]; Record = $parts[3]; Time = $parts[4]; Id = $parts[5]; Source = $parts[6]; Values = ''; Text = '' }
        } elseif ($parts[0] -eq 'values') { $found[$parts[1]].Values = $parts[2] }
        elseif ($parts[0] -eq 'text') { $found[$parts[1]].Text = $parts[2] }
    }
    @($found.Values)
}

# ---- What Windows says

# $From: what Get-WinEvent is given, such as @{ LogName = 'System' } or @{ Path = $file }.
function Get-Written([hashtable]$From) { @(Get-WinEvent @From -ErrorAction SilentlyContinue) }
function Get-Newest([string]$Log) { (Get-WinEvent -LogName $Log -MaxEvents 1 -ErrorAction SilentlyContinue).RecordId }
function Get-Stamp([datetime]$Time) { $Time.ToString('yyyy-MM-dd HH:mm:ss', [Globalization.CultureInfo]::InvariantCulture) }
function Get-Flat($Text) { "$Text" -replace '[\r\n\t]', ' ' }
# Without what the app writes in another way: spaces, and the signs that cannot be seen.
function Get-Squeezed($Text) { "$Text" -replace '[\s\?\p{Cf}]', '' }

# The level as the list of the app says it.
function Get-LevelName($Written) {
    if ($Written.Keywords -band 0x0010000000000000) { return 'Audit failure' }
    if ($Written.Keywords -band 0x0020000000000000) { return 'Audit success' }
    switch ([int]$Written.Level) {
        1 { 'Critical' } 2 { 'Error' } 3 { 'Warning' } 0 { 'Information' } 4 { 'Information' } 5 { 'Verbose' }
        default { "Level $_" }
    }
}

# The values of an event, each with its name.
function Get-Data($Written) {
    $data = ([xml]$Written.ToXml()).Event.EventData
    if (-not $data) { return }
    foreach ($item in @($data.Data) | Where-Object { $null -ne $_ }) {
        if ($item -is [string]) { [pscustomobject]@{ Name = ''; Value = $item } }
        else { [pscustomobject]@{ Name = $item.Name; Value = "$($item.'#text')" } }
    }
}

# What makes an event itself, wherever it was saved.
function Get-WrittenKey($Written) {
    $values = @(Get-Data $Written | ForEach-Object { Get-Flat $_.Value }) -join '|'
    "$($Written.Id)|$($Written.ProviderName)|$(Get-Stamp $Written.TimeCreated)|$values"
}
function Get-SaidKey($Said) { "$($Said.Id)|$($Said.Source)|$($Said.Time)|$($Said.Values)" }

# The same things, in any order.
function Test-Same([string]$What, $Got, $Expected) {
    $mine = @($Got | Where-Object { $null -ne $_ } | ForEach-Object { "$_" } | Sort-Object)
    $theirs = @($Expected | Where-Object { $null -ne $_ } | ForEach-Object { "$_" } | Sort-Object)
    $isSame = $mine.Count -eq $theirs.Count -and ($mine -join "`n") -ceq ($theirs -join "`n")
    $found = ''
    if (-not $isSame) {
        $inMine = New-Object Collections.Generic.HashSet[string]
        $inTheirs = New-Object Collections.Generic.HashSet[string]
        $mine | ForEach-Object { [void]$inMine.Add($_) }
        $theirs | ForEach-Object { [void]$inTheirs.Add($_) }
        $missing = @($theirs | Where-Object { -not $inMine.Contains($_) } | Select-Object -First 3) -join ' ; '
        $extra = @($mine | Where-Object { -not $inTheirs.Contains($_) } | Select-Object -First 3) -join ' ; '
        $found = "$($mine.Count) and not $($theirs.Count); missing: $missing; not expected: $extra"
    }
    Test-Fact $What $isSame $found
}

# ---- The logs of the tests

function Assert-Virtual {
    $computer = Get-CimInstance Win32_ComputerSystem
    if ("$($computer.Manufacturer) $($computer.Model)" -notmatch 'VirtualBox|VMware|Virtual Machine|QEMU') { throw 'This is not a virtual machine: nothing was done.' }
}

# A log of our own with 40 events: two sources, four categories, every type, some with bytes, in two groups 3 s apart.
# Only the first 8 letters of the name of a log count for Windows.
function Add-TestLog {
    Assert-Virtual
    $tag = [guid]::NewGuid().ToString('N').Substring(0, 4)
    $script:smallLog = "RsvcT$tag"; $script:sourceA = "rsvc-a-$tag"; $script:sourceB = "rsvc-b-$tag"
    New-EventLog -LogName $script:smallLog -Source $script:sourceA, $script:sourceB
    Start-Sleep 5 # until then an event can end in "Application"
    $types = 'Information', 'Warning', 'Error', 'SuccessAudit', 'FailureAudit'
    $script:logBegin = Get-Date
    foreach ($i in 1..40) {
        if ($i -eq 21) { $script:logMiddle = Get-Date; Start-Sleep 3 }
        $source = if ($i % 3) { $script:sourceA } else { $script:sourceB }
        [byte[]]$bytes = @()
        if ($i % 4 -eq 0) { $bytes = 1, 2, 3, $i }
        $writer = New-Object Diagnostics.EventLog $script:smallLog, '.', $source
        $writer.WriteEntry("rsvc event $i $([char]0xE8) & <x>", [Diagnostics.EventLogEntryType]$types[$i % 5], $i, [int16](1 + $i % 4), $bytes)
        $writer.Dispose()
    }
    foreach ($attempt in 1..30) { if ((Get-Written @{ LogName = $script:smallLog }).Count -ge 40) { return }; Start-Sleep 1 }
    throw 'the events of the test log were not written'
}

# About 20 MB, the largest size of "System": 10000 events, one in a thousand with a word to be found.
function Add-BigLog {
    Assert-Virtual
    # Sometimes a new log loses some of so many events: then another one is made.
    foreach ($time in 1..3) {
        $found = Write-BigLog
        if ($found -ge 10000) { return }
        $size = (Get-WinEvent -ListLog $script:bigLog).MaximumSizeInBytes
        Remove-EventLog -LogName $script:bigLog
    }
    throw "the events of the large log were not written: $found of 10000, in a log of at most $size bytes"
}

# Answers with how many events the log has.
function Write-BigLog {
    $tag = [guid]::NewGuid().ToString('N').Substring(0, 4)
    $script:bigLog = "RsvcB$tag"
    New-EventLog -LogName $script:bigLog -Source "rsvc-big-$tag"
    Limit-EventLog -LogName $script:bigLog -MaximumSize 65536KB -OverflowAction OverwriteAsNeeded
    Start-Sleep 5
    # Much more than they need: near the limit Windows deletes the oldest. Until it knows the new size, the oldest events are lost.
    foreach ($attempt in 1..30) { if ((Get-WinEvent -ListLog $script:bigLog).MaximumSizeInBytes -ge 65536KB) { break }; Start-Sleep 1 }
    $writer = New-Object Diagnostics.EventLog $script:bigLog, '.', "rsvc-big-$tag"
    $filler = 'x' * 800
    foreach ($i in 1..10000) {
        $needle = if ($i % 1000 -eq 0) { ' rsvcneedle' }
        $writer.WriteEntry("number $i$needle $filler", [Diagnostics.EventLogEntryType]::Information, 1000 + $i % 10)
    }
    $writer.Dispose()
    $count = -1
    foreach ($attempt in 1..60) {
        $before = $count
        $count = [long](Get-WinEvent -ListLog $script:bigLog).RecordCount
        # Those that did not arrive in 10 s do not arrive any more.
        if ($count -ge 10000) { break }
        if ($count -ne $before) { $since = $attempt } elseif ($attempt - $since -ge 10) { break }
        Start-Sleep 1
    }
    $count
}

# Everything that the tests of this file leave behind, also those of a run that stopped half-way.
function Remove-LogEntries {
    $logs = Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services\EventLog' -ErrorAction SilentlyContinue
    foreach ($log in $logs | Where-Object { $_.PSChildName -cmatch '^Rsvc[TB][0-9a-f]{4}$' }) { Remove-EventLog -LogName $log.PSChildName }
    foreach ($place in "$logsViewer\Views\rsvc-test", "$logsViewer\ExternalLogs\rsvc-test", $logsWork) {
        Remove-Item $place -Recurse -Force -ErrorAction SilentlyContinue
    }
    # Those that the Event Viewer itself made of our files.
    Get-ChildItem "$logsViewer\ExternalLogs" -Recurse -Filter '*.xml' -ErrorAction SilentlyContinue |
        Where-Object { Select-String -Path $_.FullName -SimpleMatch 'rsvc-test' -Quiet } | Remove-Item -Force
}

# ---- 1. Number and content of the events

function Test-Content([string]$Log) {
    $newest = Get-Newest $Log
    $said = Invoke-Probe '--logs', 'lines', $Log 900
    $lines = @($said.Lines | Where-Object { $_ -like "line`t*" })
    Test-Fact "${Log}: the lines are read" ($said.InTime -and $said.Code -eq 0 -and $lines.Count -gt 0) "$($said.Lines | Select-Object -First 3) $($said.Errors)"
    if (-not $lines.Count) { return }
    $range = $lines | ForEach-Object { [uint64]$_.Split("`t")[1] } | Measure-Object -Minimum -Maximum
    Test-Fact "${Log}: the newest event is there" ($range.Maximum -ge $newest) "$($range.Maximum), and $newest was written before"
    $written = @{}
    foreach ($one in Get-Written @{ LogName = $Log }) {
        if ($one.RecordId -ge $range.Minimum -and $one.RecordId -le $range.Maximum) { $written["$($one.RecordId)"] = $one }
    }
    # A full log can lose its oldest events in the meantime.
    $oldest = ($written.Values | Measure-Object RecordId -Minimum).Minimum
    $mine = $lines | Where-Object { [uint64]$_.Split("`t")[1] -ge $oldest }
    $theirs = $written.Values | ForEach-Object { "line`t$($_.RecordId)`t$(Get-Stamp $_.TimeCreated)`t$(Get-LevelName $_)`t$($_.ProviderName)`t$($_.Id)" }
    Test-Same "${Log}: the same events, with the same time, level, source and number" $mine $theirs
    Test-Fact "${Log}: none is unreadable" ($said.Lines -contains "unreadable`t0") ($said.Lines | Where-Object { $_ -like 'unreadable*' })

    $wrong = @()
    $sentences = 0
    foreach ($line in $said.Lines) {
        $parts = $line.Split("`t")
        if ($parts[0] -ne 'text' -and $parts[0] -ne 'missing') { continue }
        $one = $written[$parts[1]]
        if (-not $one) { continue }
        $sentences++
        $expected = Get-Squeezed $one.Message
        if ($parts[0] -eq 'missing') { if ($expected) { $wrong += $parts[1] } }
        elseif ($parts[2].EndsWith([string][char]0x2026)) {
            if (-not $expected.StartsWith((Get-Squeezed $parts[2]).TrimEnd([char]0x2026), [StringComparison]::Ordinal)) { $wrong += $parts[1] }
        } elseif ((Get-Squeezed $parts[2]) -cne $expected) { $wrong += $parts[1] }
    }
    Test-Fact "${Log}: $sentences sentences as those of Windows" ($sentences -gt 0 -and -not $wrong.Count) "$($wrong.Count) differ: $($wrong | Select-Object -First 5)"
    Test-WholeEvents $Log $written
    Test-Columns $Log $written
}

# The category as Windows gives it. In one session Windows repeats the first name of a source for its other events too, so each
# kind of event is asked in a new one.
function Get-TaskName([string]$Log, $One) {
    $kind = "$($One.ProviderName)|$($One.Id)|$($One.Version)|$($One.Level)|$($One.Task)|$($One.Opcode)"
    if ($script:taskNames.ContainsKey($kind)) { return $script:taskNames[$kind] }
    $session = New-Object Diagnostics.Eventing.Reader.EventLogSession
    try {
        $query = New-Object Diagnostics.Eventing.Reader.EventLogQuery $Log, 'LogName', "*[System[EventRecordID=$($One.RecordId)]]"
        $query.Session = $session
        $reader = New-Object Diagnostics.Eventing.Reader.EventLogReader $query
        $again = $reader.ReadEvent()
        if (-not $again) { throw "the event $($One.RecordId) of $Log is not there any more" }
        $name = "$($again.TaskDisplayName)".Trim()
        $reader.Dispose()
    } finally { $session.Dispose() }
    $script:taskNames[$kind] = $name
    $name
}
$script:taskNames = @{}

# The newest 400, every field. $Written: what Windows said, by record number.
function Test-WholeEvents([string]$Log, [hashtable]$Written) {
    $said = Invoke-Probe '--logs', 'events', $Log 900
    $fields = @{}; $values = @{}; $bytes = @{}
    foreach ($line in $said.Lines) {
        $parts = $line.Split("`t")
        if ($parts[0] -eq 'field') {
            if (-not $fields[$parts[1]]) { $fields[$parts[1]] = @{} }
            $fields[$parts[1]][$parts[2]] = $parts[3]
        } elseif ($parts[0] -eq 'value') { $values[$parts[1]]++ }
        elseif ($parts[0] -eq 'binary') { $bytes[$parts[1]] = [int]$parts[2] }
    }
    $wrong = @()
    $compared = 0
    foreach ($number in @($fields.Keys)) {
        $one = $Written[$number]
        if (-not $one) { continue }
        $compared++
        $task = ''
        $named = Get-TaskName $Log $one
        if ($named -and $named -ne 'none') { $task = $named }
        elseif ($one.Task) { $task = "$($one.Task)" }
        $level = if ($one.LevelDisplayName) { $one.LevelDisplayName.Trim() } else { Get-LevelName $one }
        $expected = @{
            'Log' = $one.LogName; 'Source' = $one.ProviderName; 'Event ID' = "$($one.Id)"; 'Record number' = "$($one.RecordId)"
            'Computer' = $one.MachineName; 'Date and time' = (Get-Stamp $one.TimeCreated); 'Process ID' = "$($one.ProcessId)"
            'Thread ID' = "$($one.ThreadId)"; 'Version' = "$($one.Version)"; 'Task category' = $task; 'Level' = $level
        }
        foreach ($name in $expected.Keys) {
            if ("$($fields[$number][$name])".Trim() -cne "$($expected[$name])") { $wrong += "$number ${name}: '$($fields[$number][$name])' and not '$($expected[$name])'" }
        }
        $data = ([xml]$one.ToXml()).Event.EventData
        if ($data) {
            $count = @($data.Data | Where-Object { $null -ne $_ }).Count
            if ([int]$values[$number] -ne $count) { $wrong += "$number values: $([int]$values[$number]) and not $count" }
            $length = "$($data.Binary)".Length / 2
            if ($bytes[$number] -ne $length) { $wrong += "$number bytes: $($bytes[$number]) and not $length" }
        }
    }
    Test-Fact "${Log}: the fields of $compared whole events" ($compared -gt 0 -and -not $wrong.Count) "$($wrong.Count) differ: $($wrong | Select-Object -First 5)"
}

function Test-Columns([string]$Log, [hashtable]$Written) {
    $said = Invoke-Probe '--logs', 'columns', $Log 900
    if (-not $said.Lines.Count) { Test-Fact "${Log}: the columns are read" $false $said.Errors; return }
    $titles = $said.Lines[0].Split("`t")
    $at = @{}
    foreach ($i in 0..($titles.Count - 1)) { $at[$titles[$i]] = $i }
    $wrong = @()
    $compared = 0
    foreach ($line in $said.Lines | Select-Object -Skip 1) {
        $parts = $line.Split("`t")
        $one = $Written[$parts[0]]
        if (-not $one) { continue }
        $compared++
        $expected = @{
            id = "$($one.Id)"; source = $one.ProviderName; computer = $one.MachineName; log = $one.LogName
            time = (Get-Stamp $one.TimeCreated); process_id = "$($one.ProcessId)"; thread_id = "$($one.ThreadId)"
        }
        foreach ($name in $expected.Keys) {
            if ($parts[$at[$name]] -cne "$($expected[$name])") { $wrong += "$($parts[0]) ${name}: '$($parts[$at[$name]])' and not '$($expected[$name])'" }
        }
    }
    Test-Fact "${Log}: the columns of $compared events" ($compared -gt 0 -and -not $wrong.Count) "$($wrong.Count) differ: $($wrong | Select-Object -First 5)"
}

# ---- 2. Filters

# Each case: What; Ask, the lines of the filter for the app; and either Where, the same choice made on every event of
# Get-WinEvent, or Xml, a question that Get-WinEvent is given as it is. Span: for a time counted back from now.
function Test-Filters([string]$Log, [hashtable[]]$Cases) {
    $events = Get-Written @{ LogName = $Log }
    $top = ($events | Measure-Object RecordId -Maximum).Maximum
    foreach ($case in $Cases) {
        $now = Get-Date
        $answer = Invoke-Logs (@('do=read', "log=$Log") + $case.Ask) 600
        Test-Fact "$Log, $($case.What): the filter is accepted" (-not $answer.Problem) $answer.Problem
        if ($answer.Problem) { continue }
        if ($case.Xml) {
            $expected = @(Get-WinEvent -FilterXml ([xml]$case.Xml) -ErrorAction SilentlyContinue | Where-Object { $_.RecordId -le $top })
        } else { $expected = @($events | Where-Object -FilterScript $case.Where) }
        $got = @(Get-Numbers $answer.Lines | Where-Object { $_ -le $top })
        $expected = @($expected | ForEach-Object { [uint64]$_.RecordId })
        if ($case.Span) {
            # Those near the edge of the time can be on either side.
            $edge = $now - $case.Span
            $near = @($events | Where-Object { [Math]::Abs(($_.TimeCreated - $edge).TotalSeconds) -lt 120 } | ForEach-Object { [uint64]$_.RecordId })
            $got = @($got | Where-Object { $near -notcontains $_ })
            $expected = @($expected | Where-Object { $near -notcontains $_ })
        }
        Test-Fact "  it has something to find" ($expected.Count -gt 0) 'nothing: the case tests nothing'
        Test-Same "  $($expected.Count) events, the same as Windows" $got $expected
    }
}

function Test-TestLogFilters {
    $computer = (Get-Written @{ LogName = $script:smallLog } | Select-Object -First 1).MachineName
    # Whole seconds, which the app keeps.
    $from = $script:logBegin.AddSeconds(-2); $from = $from.AddTicks(-($from.Ticks % 10000000))
    $to = $script:logMiddle.AddSeconds(1); $to = $to.AddTicks(-($to.Ticks % 10000000))
    $two = "source=$script:sourceA", "source=$script:sourceB"
    Test-Filters $script:smallLog @(
        @{ What = 'errors and warnings'; Ask = , 'levels=Error,Warning'; Where = { $_.Level -eq 2 -or $_.Level -eq 3 } }
        @{ What = 'information, which is also level 0'; Ask = , 'levels=Information'; Where = { $_.Level -eq 4 -or $_.Level -eq 0 } }
        @{ What = 'numbers, ranges and one left out'; Ask = , 'ids=1-5,9,30-33,-3,-31'; Where = { ((($_.Id -ge 1 -and $_.Id -le 5) -or $_.Id -eq 9 -or ($_.Id -ge 30 -and $_.Id -le 33))) -and $_.Id -ne 3 -and $_.Id -ne 31 } }
        @{ What = 'only numbers left out'; Ask = , 'ids=-2,-6-8'; Where = { $_.Id -ne 2 -and ($_.Id -lt 6 -or $_.Id -gt 8) } }
        @{ What = 'one source'; Ask = , "source=$script:sourceA"; Where = { $_.ProviderName -eq $script:sourceA } }
        @{ What = 'two sources'; Ask = $two; Where = { $_.ProviderName -eq $script:sourceA -or $_.ProviderName -eq $script:sourceB } }
        @{ What = 'tasks of one source'; Ask = "source=$script:sourceA", 'task=1', 'task=3'; Where = { $_.ProviderName -eq $script:sourceA -and ($_.Task -eq 1 -or $_.Task -eq 3) } }
        @{ What = 'keywords: audit success'; Ask = , 'keywords=9007199254740992'; Where = { $_.Keywords -band 0x0020000000000000 } }
        @{ What = 'keywords: classic'; Ask = , 'keywords=36028797018963968'; Where = { $_.Keywords -band 0x0080000000000000 } }
        @{ What = 'computer'; Ask = , "computer=$computer"; Where = { $_.MachineName -eq $computer } }
        @{ What = 'last hour'; Ask = , 'logged=hour'; Span = [timespan]::FromHours(1); Where = { $_.TimeCreated -ge (Get-Date).AddHours(-1) } }
        @{ What = 'between two times'; Ask = "from=$(Get-Stamp $from)", "to=$(Get-Stamp $to)"; Where = { $_.TimeCreated -ge $from -and $_.TimeCreated -lt $to.AddSeconds(1) } }
        @{ What = 'many together'; Ask = @('levels=Error,Warning,Information', 'ids=1-30,-7', 'logged=24hours', "computer=$computer") + $two
            Where = { @(0, 2, 3, 4) -contains [int]$_.Level -and $_.Id -le 30 -and $_.Id -ne 7 -and $_.MachineName -eq $computer } }
    )
}

function Test-SystemFilters {
    $xml = "<QueryList><Query Id=`"0`" Path=`"System`"><Select Path=`"System`">*[System[Provider[@Name='Service Control Manager']]]</Select>" +
        "<Suppress Path=`"System`">*[System[(EventID=7036)]]</Suppress></Query></QueryList>"
    [IO.File]::WriteAllText("$logsWork\question.xml", $xml)
    $aboutName = 'rsvc-test-ev-error'; $aboutDisplay = (Get-Service $aboutName).DisplayName
    # Its display name has a letter with an accent, quotes and "&".
    $oddName = 'rsvc-test-ev-nofile'; $oddDisplay = (Get-Service $oddName).DisplayName
    Test-Filters 'System' @(
        @{ What = 'user by SID'; Ask = , 'user=S-1-5-18'; Where = { "$($_.UserId)" -eq 'S-1-5-18' } }
        @{ What = 'user by name'; Ask = , 'user=SYSTEM'; Where = { "$($_.UserId)" -eq 'S-1-5-18' } }
        @{ What = 'one source'; Ask = , 'source=Service Control Manager'; Where = { $_.ProviderName -eq 'Service Control Manager' } }
        @{ What = 'a range without one, last 30 days'; Ask = 'ids=7000-7045,-7036', 'logged=30days'; Span = [timespan]::FromDays(30)
            Where = { $_.Id -ge 7000 -and $_.Id -le 7045 -and $_.Id -ne 7036 -and $_.TimeCreated -ge (Get-Date).AddDays(-30) } }
        @{ What = 'problems of the last 7 days'; Ask = 'levels=Critical,Error,Warning', 'logged=7days'; Span = [timespan]::FromDays(7)
            Where = { @(1, 2, 3) -contains [int]$_.Level -and $_.TimeCreated -ge (Get-Date).AddDays(-7) } }
        @{ What = 'XML written by hand'; Ask = , "xml=$logsWork\question.xml"; Xml = $xml }
        @{ What = 'about a service'; Ask = "about-service=$aboutName", "about-display=$aboutDisplay"
            Where = { $_.ProviderName -eq 'Service Control Manager' -and @(Get-Data $_ | Where-Object { $_.Value -eq $aboutName -or $_.Value -eq $aboutDisplay }).Count } }
        @{ What = 'about a service with a strange name'; Ask = "about-service=$oddName", "about-display=$oddDisplay"
            Where = { $_.ProviderName -eq 'Service Control Manager' -and @(Get-Data $_ | Where-Object { $_.Value -eq $oddName -or $_.Value -eq $oddDisplay }).Count } }
    )
}

# The history of the tasks of events.ps1: real runs, with the history on.
function Test-TaskFilters {
    $cases = foreach ($name in 'ev-small', 'ev-twice', "ev $([char]0xE8) & 'odd'") {
        $path = "\rsvc-test\$name"
        @{ What = "about the task $path"; Ask = , "about-task=$path"
            Where = [scriptblock]::Create("@(Get-Data `$_ | Where-Object { (`$_.Name -eq 'TaskName' -or `$_.Name -eq 'TaskPath') -and `$_.Value -eq '$($path -replace "'", "''")' }).Count") }
    }
    Test-Filters $history $cases
}

# ---- 3. A log of 20 MB

function Test-BigLog {
    Add-BigLog
    $size = (Get-WinEvent -ListLog $script:bigLog).FileSize
    Test-Fact 'the large log is about 20 MB' ($size -ge 15MB) "$size bytes"
    $events = Get-Written @{ LogName = $script:bigLog }
    $numbers = @($events | ForEach-Object { $_.RecordId })

    $answer = Invoke-Logs 'do=read', "log=$script:bigLog" 120
    Test-Fact "it is read whole ($([int]$answer.Seconds) s, at most 120)" (-not $answer.Problem) $answer.Problem
    Test-Same '  every event' (Get-Numbers $answer.Lines) $numbers

    $answer = Invoke-Logs 'do=order', "log=$script:bigLog", 'column=id' 180
    Test-Fact "it is ordered by number ($([int]$answer.Seconds) s, at most 180)" (-not $answer.Problem) $answer.Problem
    $ids = @{}
    foreach ($one in $events) { $ids["$($one.RecordId)"] = $one.Id }
    $ordered = @(Get-Numbers $answer.Lines)
    $previous = 0; $misplaced = 0
    foreach ($number in $ordered) { $id = $ids["$number"]; if ($id -lt $previous) { $misplaced++ }; $previous = $id }
    Test-Fact '  in order' ($ordered.Count -eq $numbers.Count -and -not $misplaced) "$($ordered.Count) events, $misplaced out of place"

    $said = Invoke-Probe '--logs', 'find', $script:bigLog, 'rsvcneedle' 600
    Test-Fact "it is searched ($([int]$said.Seconds) s, at most 600)" ($said.InTime -and $said.Code -eq 0) $said.Errors
    $line = $said.Lines | Where-Object { $_ -like "text`t*" } | Select-Object -First 1
    $found = @("$line".Split("`t")[1] -split ',' | Where-Object { $_ })
    $expected = @($events | Where-Object { "$($_.Properties[0].Value)" -match 'rsvcneedle' } | ForEach-Object { $_.RecordId })
    Test-Fact '  there are ten to find' ($expected.Count -eq 10) $expected.Count
    Test-Same '  the same events' $found $expected

    $answer = Invoke-Logs 'do=read', "log=$script:bigLog", 'ids=1003' 120
    Test-Same 'it is filtered' (Get-Numbers $answer.Lines) @($events | Where-Object { $_.Id -eq 1003 } | ForEach-Object { $_.RecordId })
}

# ---- 4. Views

# The events that Windows gives for the question of a file of a view, and those that the app gives when it opens it.
function Test-ViewEvents([string]$What, [string]$File, [string[]]$Ask, [hashtable]$Tops) {
    $list = ([xml][IO.File]::ReadAllText($File)).ViewerConfig.QueryConfig.QueryNode.QueryList
    $expected = @(Get-WinEvent -FilterXml ([xml]$list.OuterXml) -ErrorAction SilentlyContinue |
        Where-Object { $_.RecordId -le $Tops[$_.LogName] } | ForEach-Object { "$($_.LogName)|$($_.RecordId)" })
    $answer = Invoke-Logs (@('do=read', 'full=yes') + $Ask) 600
    Test-Fact "${What}: the app opens it" (-not $answer.Problem) $answer.Problem
    $got = @(Read-Events $answer.Lines | Where-Object { [uint64]$_.Record -le $Tops[$_.Log] } | ForEach-Object { "$($_.Log)|$($_.Record)" })
    Test-Fact '  it has events' ($expected.Count -gt 0) 'Windows finds none'
    Test-Same '  the same events as Windows' $got $expected
}

function Test-Views {
    $shelves = "$logsWork\shelves"
    New-Item -ItemType Directory -Force "$shelves\user", "$shelves\shared", "$shelves\app" | Out-Null
    $tops = @{ $script:smallLog = (Get-Newest $script:smallLog); System = (Get-Newest 'System') }
    $name = "rsvc app view $([char]0xE8) & <x>"
    $exported = "$logsWork\exported.xml"
    $answer = Invoke-Logs 'do=save-view', "shelves=$shelves", "name=$name", 'description=made by the tests', 'folder=rsvc-test', "in=$script:smallLog", 'in=System', 'levels=Error,Warning', "target=$exported"
    Test-Fact 'a view is saved by the app' (-not $answer.Problem) $answer.Problem
    if (-not $answer.Problem) {
        $file = ($answer.Lines | Where-Object { $_ -like "view`t*" } | Select-Object -First 1).Split("`t")[1]
        Test-Fact '  in its folder, with a name as those of the Event Viewer' ($file -like "$shelves\user\Views\rsvc-test\View_*.xml" -and (Test-Path $file)) $file
        $text = [IO.File]::ReadAllText($file)
        $view = ([xml]$text).ViewerConfig
        Test-Fact '  without an XML declaration' (-not $text.StartsWith('<?xml')) $text
        Test-Fact '  with its name, description and question' ($view.QueryConfig.QueryNode.Name -ceq $name -and $view.QueryConfig.QueryNode.Description -ceq 'made by the tests' -and $view.QueryConfig.QueryNode.QueryList) $text
        Test-ViewEvents 'the view of the app' $file @("view-id=$file", "shelves=$shelves") $tops

        $answer = Invoke-Logs 'do=read-view', "target=$exported"
        Test-Fact 'the exported view is imported again' (-not $answer.Problem) $answer.Problem
        Test-Fact '  with the same name' ($answer.Lines -ccontains "name`t$name") ($answer.Lines -join ' ; ')
        $question = ($answer.Lines | Where-Object { $_ -like "xml`t*" } | Select-Object -First 1)
        Test-Fact '  and the same question' ($question -and ([xml]$question.Substring(4)).QueryList.OuterXml -ceq $view.QueryConfig.QueryNode.QueryList.OuterXml) $question
    }

    # As the Event Viewer writes it, put in its own folder.
    $name = "rsvc view of Windows $([char]0xE8)"
    $file = "$logsViewer\Views\rsvc-test\View_9001.xml"
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    $query = "<QueryList><Query Id=`"0`" Path=`"$script:smallLog`"><Select Path=`"$script:smallLog`">*[System[(Level=2 or Level=3)]]</Select></Query></QueryList>"
    $config = "<ViewerConfig><QueryConfig><QueryParams><Simple><BySource>False</BySource><Channel>$script:smallLog</Channel><Level>2,3</Level>" +
        "<RelativeTimeInfo>0</RelativeTimeInfo></Simple></QueryParams><QueryNode><Name>$name</Name><Description>Made as the Event Viewer does</Description>" +
        "<SuppressQueryExecutionErrors>1</SuppressQueryExecutionErrors>$query</QueryNode></QueryConfig>" +
        "<ResultsConfig><Columns><Column Name=`"Level`" Type=`"System.String`" Path=`"Event/System/Level`" Visible=`"`">217</Column></Columns></ResultsConfig></ViewerConfig>"
    [IO.File]::WriteAllText($file, $config)
    $answer = Invoke-Logs 'do=library'
    Test-Fact 'the app reads the views of the Event Viewer' (-not $answer.Problem) $answer.Problem
    $line = $answer.Lines | Where-Object { $_ -like "view`t*`tfalse`trsvc-test`t$name" } | Select-Object -First 1
    Test-Fact '  with the same name and folder' ([bool]$line) ($answer.Lines -join ' ; ')
    if ($line) { Test-ViewEvents 'the view of the Event Viewer' $file @("view-id=$($line.Split("`t")[1])") $tops }
}

# ---- 5. Saved logs

function Save-Log([string]$Format, [string]$Target, [string[]]$Ask) {
    $answer = Invoke-Logs (@('do=save', "format=$Format", "target=$Target") + $Ask) 600
    Test-Fact "the app saves $(Split-Path $Target -Leaf)" (-not $answer.Problem -and [bool]($answer.Lines -like "saved`t*") -and (Test-Path $Target)) "$($answer.Problem) $($answer.Lines -join ' ; ')"
}

# Lines of a table saved as text or CSV, each with Level, Time, Source and Id.
function Test-Rows([string]$What, $Rows, $Written) {
    $byKey = @{}
    foreach ($one in $Written) { $byKey["$(Get-Stamp $one.TimeCreated)|$($one.ProviderName)|$($one.Id)"] = $one }
    $mine = @(); $wrong = @()
    foreach ($row in $Rows) {
        $time = [datetime]::MinValue
        $stamp = if ([datetime]::TryParse($row.Time, [ref]$time)) { Get-Stamp $time } else { $row.Time }
        $key = "$stamp|$($row.Source)|$($row.Id)"
        $mine += $key
        $one = $byKey[$key]
        if ($one -and @((Get-LevelName $one), $one.LevelDisplayName) -notcontains $row.Level) { $wrong += "${key}: $($row.Level)" }
    }
    Test-Same "${What}: the same events, times, sources and numbers" $mine @($byKey.Keys)
    Test-Fact "${What}: the same levels" (-not $wrong.Count) ($wrong | Select-Object -First 5)
}

function Test-TextAndCsv($Written, [string[]]$Ask) {
    $columns = 'columns=level,time,source,id'
    # The sentence is always the last one.
    $titles = 'Level', 'Date and time', 'Source', 'Event ID', 'Sentence'
    $target = "$logsWork\saved.txt"
    Save-Log 'txt' $target ($Ask + $columns)
    if (Test-Path $target) {
        $lines = @([IO.File]::ReadAllLines($target) | Where-Object { $_ })
        Test-Fact '  text: a line of titles' ($lines[0] -ceq ($titles -join "`t")) $lines[0]
        $rows = foreach ($line in $lines | Select-Object -Skip 1) { $p = $line.Split("`t"); [pscustomobject]@{ Level = $p[0]; Time = $p[1]; Source = $p[2]; Id = $p[3] } }
        Test-Rows 'text' $rows $Written
    }
    $target = "$logsWork\saved.csv"
    Save-Log 'csv' $target ($Ask + $columns)
    if (Test-Path $target) {
        $rows = @(Import-Csv $target -Delimiter ',' -Encoding UTF8 |
            ForEach-Object { [pscustomobject]@{ Level = $_.'Level'; Time = $_.'Date and time'; Source = $_.'Source'; Id = $_.'Event ID' } })
        Test-Rows 'CSV' $rows $Written
    }
}

function Test-XmlFile($Written, [string[]]$Ask) {
    $target = "$logsWork\saved.xml"
    Save-Log 'xml' $target $Ask
    if (-not (Test-Path $target)) { return }
    $document = [xml][IO.File]::ReadAllText($target)
    Test-Fact '  XML: the events are inside <Events>' ($document.DocumentElement.LocalName -eq 'Events') $document.DocumentElement.LocalName
    $mine = foreach ($one in @($document.DocumentElement.ChildNodes | Where-Object { $_.LocalName -eq 'Event' })) {
        $id = $one.System.EventID
        if ($id -isnot [string]) { $id = $id.'#text' }
        $time = [datetime]::Parse(($one.System.TimeCreated.SystemTime -replace '(\.\d{7})\d+', '$1'), [Globalization.CultureInfo]::InvariantCulture,
            [Globalization.DateTimeStyles]::RoundtripKind).ToLocalTime()
        $values = @($one.EventData.Data | Where-Object { $null -ne $_ } | ForEach-Object { if ($_ -is [string]) { Get-Flat $_ } else { Get-Flat $_.'#text' } }) -join '|'
        "$id|$($one.System.Provider.Name)|$(Get-Stamp $time)|$values"
    }
    Test-Same '  XML: the same events' $mine @($Written | ForEach-Object { Get-WrittenKey $_ })
}

function Test-SavedLogs {
    $log = "log=$script:smallLog"
    $written = Get-Written @{ LogName = $script:smallLog }
    $keys = @($written | ForEach-Object { Get-WrittenKey $_ })

    $target = "$logsWork\saved.evtx"
    Save-Log 'evtx' $target @($log)
    if (Test-Path $target) { Test-Same '  Windows opens it, with the same events' @(Get-Written @{ Path = $target } | ForEach-Object { Get-WrittenKey $_ }) $keys }

    $target = "$logsWork\exported.evtx"
    & wevtutil.exe epl $script:smallLog $target '/ow:true'
    $answer = Invoke-Logs 'do=read', 'full=yes', "file=$target" 600
    Test-Fact 'the app opens a log exported by Windows' (-not $answer.Problem) $answer.Problem
    Test-Same '  with the same events' @(Read-Events $answer.Lines | ForEach-Object { Get-SaidKey $_ }) $keys

    Test-XmlFile $written @($log)
    Test-TextAndCsv $written @($log)

    # Only the chosen ones. In a log the number of a line is that of its event.
    $chosen = @($written | Where-Object { $_.Id -in 2, 7, 39 })
    $numbers = "numbers=$(@($chosen | ForEach-Object { $_.RecordId }) -join ',')"
    $target = "$logsWork\chosen.evtx"
    Save-Log 'evtx' $target @($log, $numbers)
    if (Test-Path $target) { Test-Same '  only the chosen events' @(Get-Written @{ Path = $target } | ForEach-Object { Get-WrittenKey $_ }) @($chosen | ForEach-Object { Get-WrittenKey $_ }) }

    $target = "$logsWork\sentences.evtx"
    Save-Log 'evtx' $target @($log, 'sentences=yes')
    if (Test-Path $target) {
        $texts = @(Get-ChildItem "$logsWork\LocaleMetaData" -Filter 'sentences_*.MTA' -ErrorAction SilentlyContinue)
        Test-Fact '  the sentences are next to it' ($texts.Count -ge 1) 'no file in LocaleMetaData'
        Test-Same '  Windows reads the same sentences' @(Get-Written @{ Path = $target } | ForEach-Object { Get-Squeezed $_.Message }) @($written | ForEach-Object { Get-Squeezed $_.Message })
    }
}

# ---- 7. Files that are not whole, or are not logs

function Get-Half([string]$From, [string]$To) {
    $bytes = [IO.File]::ReadAllBytes($From)
    $half = New-Object byte[] ([int]($bytes.Length / 2))
    [Array]::Copy($bytes, $half, $half.Length)
    [IO.File]::WriteAllBytes($To, $half)
}

function Test-BrokenFiles {
    $files = [ordered]@{}
    foreach ($log in @($script:smallLog, $script:bigLog) | Where-Object { $_ }) {
        & wevtutil.exe epl $log "$logsWork\whole-$log.evtx" '/ow:true'
        Get-Half "$logsWork\whole-$log.evtx" "$logsWork\half-$log.evtx"
        $files["$log cut in half"] = "$logsWork\half-$log.evtx"
    }
    [IO.File]::WriteAllBytes("$logsWork\empty.evtx", (New-Object byte[] 0))
    [IO.File]::WriteAllText("$logsWork\text.evtx", 'This is not a log.')
    $files['an empty file'] = "$logsWork\empty.evtx"
    $files['a text file'] = "$logsWork\text.evtx"
    foreach ($what in $files.Keys) {
        $answer = Invoke-Logs 'do=read', 'full=yes', "file=$($files[$what])" 600
        $isAnswered = [bool]($answer.Lines -match "^(count|error)`t")
        Test-Fact "${what}: an error or the events that can be read, never a crash" ($answer.InTime -and $answer.Code -eq 0 -and $isAnswered) "$($answer.Problem) $($answer.Lines | Select-Object -First 3)"
        if ($what -notmatch 'half') {
            Test-Fact '  an error that says why' ([bool]($answer.Lines -match "^error`t.{3,}")) ($answer.Lines | Select-Object -First 3)
        }
    }
}

# ---- All of them, from run.ps1

# A part that stops half-way does not stop the others.
function Invoke-Section([string]$What, [scriptblock]$Do) {
    "        --- $What"
    try { & $Do }
    catch { $script:failed++; "FAILED  ${What}: $_ (line $($_.InvocationInfo.ScriptLineNumber))" }
}

function Test-Logs {
    New-Item -ItemType Directory -Force $logsWork | Out-Null
    Invoke-Section 'a log of the tests is written' { Add-TestLog }
    foreach ($log in 'System', 'Application', $script:smallLog) { Invoke-Section "the events of $log" { Test-Content $log } }
    Invoke-Section 'filters on the log of the tests' { Test-TestLogFilters }
    Invoke-Section 'filters on System' { Test-SystemFilters }
    Invoke-Section 'filters about tasks, with real runs' { Test-TaskFilters }
    Invoke-Section 'a log of 20 MB' { Test-BigLog }
    Invoke-Section 'views' { Test-Views }
    Invoke-Section 'saved logs' { Test-SavedLogs }
    Invoke-Section 'files that are broken' { Test-BrokenFiles }
    Invoke-Section 'changes' { Test-LogChanges }
}

# ---- Changes: turned on and off, size, when they are full, file, cleared; and Security read

# What wevtutil says of a log, without how many events it has.
function Get-LogSettings([string]$Log) {
    (& wevtutil.exe gl $Log) -match '^\s*(enabled|channelAccess|retention|autoBackup|maxSize|logFileName):' -join "`n"
}

# The changes are made by the probe through the helper (tools/probe/src/vm_log_changes.rs): what is left is looked at from here.
function Test-LogChanges {
    Assert-Virtual
    $log, $analytic = 'Microsoft-Windows-Bits-Client/Operational', 'Microsoft-Windows-WMI-Activity/Trace'
    Add-TestLog
    $written = @(Get-Written @{ LogName = $script:smallLog } | ForEach-Object { Get-WrittenKey $_ })
    $copies = "$env:ProgramData\RustyWinAdmin\Cleared logs"
    $before = @(Get-ChildItem $copies -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
    $began = Get-Date
    & wevtutil.exe sl $log /e:true /ms:4194304 /rt:false /ab:false
    $settings = $log, $analytic | ForEach-Object { Get-LogSettings $_ }
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-log-changes $log $analytic $script:smallLog $script:sourceA
    $script:failed += [Math]::Abs($LASTEXITCODE)
    Test-Same 'the settings of the logs are as before' ($log, $analytic | ForEach-Object { Get-LogSettings $_ }) $settings

    # The copy has every event, and the Event Viewer reads files as Get-WinEvent does.
    $made = @(Get-ChildItem $copies -Filter "$($script:smallLog) *.evtx" | Where-Object { $before -notcontains $_.FullName } | Sort-Object CreationTime)
    Test-Fact 'the log was cleared twice, with a copy each time' ($made.Count -eq 2) $made.Count
    if ($made) {
        Test-Same 'the first copy has the events of the log' (Get-Written @{ Path = $made[0].FullName } | ForEach-Object { Get-WrittenKey $_ }) $written
        # Everybody, all the users, those that signed in: none of them can write.
        $others = 'S-1-1-0', 'S-1-5-32-545', 'S-1-5-11', 'S-1-5-4'
        foreach ($place in $copies, $made[0].FullName) {
            $rules = (Get-Acl $place).GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])
            $wrong = @($rules | Where-Object { $_.AccessControlType -eq 'Allow' -and $others -contains $_.IdentityReference.Value -and "$($_.FileSystemRights)" -match 'Write|Modify|FullControl|Delete|Create|Change' })
            Test-Fact "only administrators can write in $place" (-not $wrong) ($wrong | ForEach-Object { "$($_.IdentityReference) $($_.FileSystemRights)" })
        }
    }
    # Windows says in System that a log was cleared: 104, with its name.
    $said = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 104; StartTime = $began } -ErrorAction SilentlyContinue | Where-Object { $_.ToXml() -match $script:smallLog })
    Test-Fact 'Windows recorded that the log was cleared' ($said.Count -eq 2) $said.Count
    Test-Fact 'no copy to read is left' (-not (Get-ChildItem "$env:ProgramData\RustyWinAdmin\Reading" -Filter '*.evtx' -ErrorAction SilentlyContinue)) 'there is one'
}

# ---- From the window (window.ps1, which runs as administrator), and 6: the Event Viewer itself

# The window must go on answering, also while it is busy with a large log.
function Test-Answering {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Find-All '.' | Out-Null
    $script:app.Refresh()
    if ($watch.Elapsed.TotalSeconds -gt 10 -or -not $script:app.Responding) { throw "the window took $([int]$watch.Elapsed.TotalSeconds) s to answer" }
}

# Opens the Event Viewer on a file and waits until it says how many events it shows.
function Open-InViewer([string]$Arguments, [int]$Events, [string]$Picture) {
    Get-Process 'mmc' -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Process "$env:SystemRoot\System32\eventvwr.exe" $Arguments
    $viewer = Wait-For 'the Event Viewer opens' { Get-Process 'mmc' -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -match 'Event Viewer' } | Select-Object -First 1 } 90
    try {
        $inside = [Windows.Automation.AutomationElement]::FromHandle($viewer.MainWindowHandle)
        Wait-For "the Event Viewer shows $Events events" {
            # While it is filling its list the Event Viewer can refuse to be looked at.
            try { $elements = $inside.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) } catch { return $false }
            foreach ($element in $elements) {
                try { if ($element.Current.Name -match "Number of events: $Events\b") { return $true } } catch [Windows.Automation.ElementNotAvailableException] { }
            }
        } 120 | Out-Null
    } finally {
        Save-Screen $Picture
        Get-Process 'mmc' -ErrorAction SilentlyContinue | Stop-Process -Force
    }
}

function Test-LogsWindow {
    Step 'event logs: a log of 20 MB is read, and the window answers' {
        Add-BigLog
        Open-Tab 'Event logs'
        # The list of the logs was read when the tab was first opened, before this log was there.
        Send-Key 0x74 # F5
        Write-In 'Search logs' $script:bigLog
        Push-Mouse (Wait-Element "^$script:bigLog(,|$)" 60)
        Test-Answering
        # Its own: until it is read there can be those of the log that was open before.
        Wait-For 'its events are listed' { Find-All '^Information\b.*, rsvc-big-' | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'DataItem' } | Select-Object -First 1 } 120 | Out-Null
        Test-Answering
    }
    Step 'event logs: ordered by number, and the window answers' {
        Push-Mouse (Wait-For 'the title of the column' { Find-All '^Event ID$' | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'DataItem' } | Select-Object -First 1 })
        Test-Answering
        Wait-For 'the lowest number is first' {
            # Two of them: the newest event also has the lowest number, and is first even before they are ordered.
            $first = @(Find-All '^Information\b.*, rsvc-big-' | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'DataItem' } | Select-Object -First 2)
            $first.Count -eq 2 -and -not ($first | Where-Object { $_.Current.Name -notmatch ', 1000,' })
        } 180 | Out-Null
    }
    Step 'event logs: searched, and the window answers' {
        [void][Rsvc.Window]::SetForegroundWindow($script:window)
        [Windows.Forms.SendKeys]::SendWait('^f')
        [void](Wait-Element '^Search events$')
        Write-In 'Search events' 'rsvcneedle'
        Send-Key 0x0D
        foreach ($i in 1..3) { Start-Sleep 1; Test-Answering }
        Wait-For 'one is found' { Find-All 'number \d+000 rsvcneedle' | Select-Object -First 1 } 300 | Out-Null
        Send-Key 0x1B
    }
    Step 'event logs: the Event Viewer opens a log saved by the app' {
        Add-TestLog
        $target = "$logsWork\for-viewer.evtx"
        $answer = Invoke-Logs 'do=save', 'format=evtx', "target=$target", "log=$script:smallLog" 600
        if ($answer.Problem) { throw $answer.Problem }
        Open-InViewer "/l:`"$target`"" 40 "$Pictures\viewer-log.png"
    }
    Step 'event logs: the Event Viewer opens a view saved by the app' {
        $shelves = "$logsWork\shelves"
        New-Item -ItemType Directory -Force "$shelves\user", "$shelves\shared", "$shelves\app" | Out-Null
        $answer = Invoke-Logs 'do=save-view', "shelves=$shelves", 'name=rsvc for the viewer', "in=$script:smallLog", 'levels=Error,Warning'
        if ($answer.Problem) { throw $answer.Problem }
        $file = ($answer.Lines | Where-Object { $_ -like "view`t*" } | Select-Object -First 1).Split("`t")[1]
        $list = ([xml][IO.File]::ReadAllText($file)).ViewerConfig.QueryConfig.QueryNode.QueryList
        $count = @(Get-WinEvent -FilterXml ([xml]$list.OuterXml)).Count
        Open-InViewer "/v:`"$file`"" $count "$Pictures\viewer-view.png"
    }
}
