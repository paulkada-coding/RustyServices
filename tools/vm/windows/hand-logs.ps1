# The part of hand-reading.ps1, which runs it, about the views and saved logs of the tab "Event logs", on Windows 11 and
# without administrator rights: from 47 of docs/vm-tests.md. By itself it does nothing. The rest is in run.ps1 (logs.ps1).
. "$PSScriptRoot\..\logs.ps1"
$logsWork = "$env:TEMP\rsvc-logs"
$logsProbe = "$PSScriptRoot\..\rsvc-probe.exe"

Step '47 a log of Windows saved and read without administrator rights' {
    $top = Get-Newest 'System'
    $question = "<QueryList><Query Id=`"0`" Path=`"System`"><Select Path=`"System`">*[System[(Level=1 or Level=2 or Level=3) and EventRecordID &lt;= $top]]</Select></Query></QueryList>"
    $expected = @(Get-WinEvent -FilterXml ([xml]$question) | ForEach-Object { Get-WrittenKey $_ })
    New-Item -ItemType Directory -Force $logsWork | Out-Null
    [IO.File]::WriteAllText("$logsWork\question.xml", $question)

    $saved = "$logsWork\system.evtx"
    $answer = Invoke-Logs 'do=save', 'format=evtx', "target=$saved", 'log=System', "xml=$logsWork\question.xml" 600
    Assert 'saving' $answer.Problem ''
    Assert 'what Windows reads of the file of the app' @(Get-Written @{ Path = $saved }).Count $expected.Count

    $exported = "$logsWork\exported.evtx"
    & wevtutil.exe epl System $exported "/q:*[System[(Level=1 or Level=2 or Level=3) and EventRecordID <= $top]]" '/ow:true'
    $answer = Invoke-Logs 'do=read', 'full=yes', "file=$exported" 600
    Assert 'reading' $answer.Problem ''
    $found = @(Read-Events $answer.Lines | ForEach-Object { Get-SaidKey $_ })
    Assert 'what the app reads of the file of Windows' (($found | Sort-Object) -join "`n") (($expected | Sort-Object) -join "`n")
} 'reading'
Step '48 a view saved and read without administrator rights' {
    $shelves = "$logsWork\shelves"
    New-Item -ItemType Directory -Force "$shelves\user", "$shelves\shared", "$shelves\app" | Out-Null
    $top = Get-Newest 'System'
    $answer = Invoke-Logs 'do=save-view', "shelves=$shelves", 'name=rsvc without rights', 'in=System', 'levels=Critical,Error'
    Assert 'saving' $answer.Problem ''
    $file = ($answer.Lines | Where-Object { $_ -like "view`t*" } | Select-Object -First 1).Split("`t")[1]
    $list = ([xml][IO.File]::ReadAllText($file)).ViewerConfig.QueryConfig.QueryNode.QueryList
    $expected = @(Get-WinEvent -FilterXml ([xml]$list.OuterXml) | Where-Object { $_.RecordId -le $top } | ForEach-Object { "$($_.RecordId)" })
    $answer = Invoke-Logs 'do=read', 'full=yes', "view-id=$file", "shelves=$shelves" 600
    Assert 'opening' $answer.Problem ''
    $found = @(Read-Events $answer.Lines | Where-Object { [uint64]$_.Record -le $top } | ForEach-Object { $_.Record })
    Assert 'the events' (($found | Sort-Object) -join ' ') (($expected | Sort-Object) -join ' ')
    Remove-Item $logsWork -Recurse -Force
} 'reading'
