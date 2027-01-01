# Tasks that start when an event happens: see docs/events.md. Loaded by run.ps1, whose $folder and $script:failed it uses, and after
# events.ps1; by itself it does nothing. ONLY FOR A VIRTUAL MACHINE.
#
# The program (tools/probe/src/vm_tasks/events.rs) makes, edits and deletes the tasks as the app does. Here the events are written, and
# Windows says which tasks really started. The names have to be the same there and here.

$eventSource = 'rsvc-test'
# The letter outside ASCII is written as a number: this version of PowerShell would read it wrong.
$eventService = "RSVC on: $([char]0xE0) &b <c> > 'd'"

# As another program could make it: several lines, two logs, something taken away, and values for its program. It waits for an event
# that nobody writes.
$othersTrigger = @"
<EventTrigger>
      <StartBoundary>2035-03-01T09:30:00</StartBoundary>
      <Enabled>true</Enabled>
      <Subscription>&lt;QueryList&gt;
  &lt;!-- of others --&gt;
  &lt;Query Id='7' Path='Application'&gt;
    &lt;Select Path='Application'&gt;*[System[Provider[@Name='$eventSource'] and (EventID=9997)]]&lt;/Select&gt;
    &lt;Select Path='System'&gt;*[System[(EventID=9997)]] and *[EventData[Data='a &amp;amp; b']]&lt;/Select&gt;
    &lt;Suppress Path='Application'&gt;*[System[(Level &amp;gt; 4)]]&lt;/Suppress&gt;
  &lt;/Query&gt;
&lt;/QueryList&gt;</Subscription>
      <Delay>PT30S</Delay>
      <ValueQueries>
        <Value name="Name">Event/System/Provider/@Name</Value>
        <Value name="Text">Event/EventData/Data</Value>
      </ValueQueries>
    </EventTrigger>
"@

function Add-EventEntries {
    [Diagnostics.EventLog]::CreateEventSource($eventSource, 'Application')
    $program = "`"$folder\rsvc-probe.exe`" --service error"
    # Both stop by themselves with an error, and Windows uses the same number for both.
    New-Service 'rsvc-test-on-a' $program -StartupType Manual -DisplayName $eventService | Out-Null
    New-Service 'rsvc-test-on-b' $program -StartupType Manual -DisplayName 'RSVC on: another' | Out-Null
    $cmd = "$env:SystemRoot\System32\cmd.exe"
    Add-FailingTask 'on-badly' $cmd '/c exit 3'
    Add-FailingTask 'on-well' $cmd '/c exit 0'
    Add-OtherTask 'other-event-mine' ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value) $othersTrigger
    Add-OtherTask 'other-event-system' 'S-1-5-18' $othersTrigger
}

# The tasks go away with the others.
function Remove-EventEntries {
    foreach ($service in @(Get-Service 'rsvc-test-on-*' -ErrorAction SilentlyContinue)) {
        Invoke-Sc stop $service.Name
        Invoke-Sc delete $service.Name
    }
    if ([Diagnostics.EventLog]::SourceExists($eventSource)) { [Diagnostics.EventLog]::DeleteEventSource($eventSource) }
}

function Write-TestEvent([int]$Number) {
    Write-EventLog -LogName Application -Source $eventSource -EventId $Number -EntryType Information -Message "Written by the tests: $Number"
}

# How many times Windows started each task, by its history: 100 is the start of a task.
function Get-Started([datetime]$After) {
    $names = @(Get-WinEvent -FilterHashtable @{ LogName = $history; Id = 100; StartTime = $After } -ErrorAction SilentlyContinue |
        ForEach-Object { ([xml]$_.ToXml()).Event.EventData.Data | Where-Object { $_.Name -eq 'TaskName' } } | ForEach-Object { $_.'#text' })
    @($names | Where-Object { $_ -like '\rsvc-test-on-*' } | ForEach-Object { $_ -replace '^\\rsvc-test-' } | Sort-Object)
}

# $Expected: everything that started from the beginning, once for each time.
function Test-Started([string]$What, [datetime]$After, [string[]]$Expected) {
    $wanted = @($Expected | Where-Object { $_ } | Sort-Object) -join ', '
    foreach ($attempt in 1..30) { if (((Get-Started $After) -join ', ') -eq $wanted) { break }; Start-Sleep 1 }
    # One more than expected can come a little later.
    Start-Sleep 4
    $found = (Get-Started $After) -join ', '
    Test-Fact $What ($found -eq $wanted) "'$found' and not '$wanted'"
}

# In a question in XML Windows loses the spaces after a character written as &amp; or &lt;: the app refuses only these names, because
# a task would never start. If one day Windows finds them, the app can accept them.
function Test-FoundInXml {
    $number = 9000
    foreach ($case in @(@('a &b', $true), @('a <b>', $true), @('a > b', $true), @("a ' &b", $true), @("a ' <b> > c", $true), @("$([char]0xE0) &b", $true), @('a & b', $false), @('a < b', $false))) {
        $text, $isFound = $case
        $number++
        Write-EventLog -LogName Application -Source $eventSource -EventId $number -EntryType Information -Message $text
        $quote = if ($text.Contains("'")) { '"' } else { "'" }
        $value = $text.Replace('&', '&amp;').Replace('<', '&lt;')
        $question = "<QueryList><Query Id=`"0`" Path=`"Application`"><Select Path=`"Application`">*[System[EventID=$number] and EventData[Data=$quote$value$quote]]</Select></Query></QueryList>"
        $log = [Diagnostics.Eventing.Reader.EventLogQuery]::new('Application', 'LogName', $question)
        foreach ($attempt in 1..5) {
            $found = $null -ne [Diagnostics.Eventing.Reader.EventLogReader]::new($log).ReadEvent()
            if ($found) { break }
            Start-Sleep 1
        }
        Test-Fact "a question in XML $(if ($isFound) { 'finds' } else { 'does not find' }) '$text'" ($found -eq $isFound) "found: $found"
    }
}

function Test-TasksOnEvents {
    Add-EventEntries
    "`nWhich texts Windows finds with a question in XML"
    Test-FoundInXml
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-task-events
    # A program that ended badly has a negative number, which must not be taken from the others.
    $script:failed += [Math]::Abs($LASTEXITCODE)

    "`nTasks that really start when an event happens"
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-task-events-real
    $script:failed += [Math]::Abs($LASTEXITCODE)
    Start-Sleep 2
    $begin = Get-Date
    Start-Sleep 1
    Write-TestEvent 78
    Test-Started 'an event with another number starts nothing' $begin @()
    Write-TestEvent 77
    Test-Started 'the event with its number starts the task' $begin @('on-number')
    Write-TestEvent 80
    Test-Started 'a question in XML, on two numbers' $begin @('on-number', 'on-xml')
    Invoke-Sc start 'rsvc-test-on-b'
    Wait-Written 'rsvc-test-on-b' $begin
    Test-Started 'the same event about another service starts nothing' $begin @('on-number', 'on-xml')
    Invoke-Sc start 'rsvc-test-on-a'
    Wait-Written 'rsvc-test-on-a' $begin
    Test-Started 'the event about its service starts the task' $begin @('on-number', 'on-service', 'on-xml')
    Start-Failing 'on-well'
    Test-Started 'a task that ends well starts nothing' $begin @('on-number', 'on-service', 'on-xml')
    Start-Failing 'on-badly'
    Test-Started 'a task that ends with an error starts the other one' $begin @('on-badly', 'on-number', 'on-service', 'on-xml')
    foreach ($name in 'on-number', 'on-xml', 'on-service', 'on-badly') {
        $result = (Get-ScheduledTaskInfo -TaskPath '\' -TaskName "rsvc-test-$name").LastTaskResult
        Test-Fact "  the program of $name ended well" ($result -eq 0) $result
    }
    foreach ($id in 'on-a', 'on-b') { Get-WrittenOfService "rsvc-test-$id" $begin | ForEach-Object { "        $id stopped: $($_.Event.Id) ($($_.Where))" } }
    # The next tests look for what was left behind.
    foreach ($task in @(Get-ScheduledTask -TaskPath '\' -TaskName 'rsvc-test-on-*' -ErrorAction SilentlyContinue)) { $task | Unregister-ScheduledTask -Confirm:$false }
}
