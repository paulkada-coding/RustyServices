# Used by hand.ps1: the tabs that only read, and what else has only to be looked at. The pictures are for a person: here it is checked that
# there is something in them, that nothing says it failed, and that the app is still the same one at the end.
function Find-Kind([string]$Kind, [string]$Pattern = '.') { Find-All $Pattern | Where-Object { $_.Current.ControlType.ProgrammaticName -match $Kind } }
$first = $script:app.Id

Step '42 the event logs are listed, and those of System are read' {
    Open-Tab 'Event logs'
    Push-Mouse (Wait-For 'the log System is listed' { Find-Kind 'TreeItem|ListItem|Button' '^System\b' | Select-Object -First 1 } 60)
    $event = Wait-For 'its events are listed' { Find-Kind 'DataItem' '^(Critical|Error|Warning|Information|Verbose)\b.*,' | Select-Object -First 1 } 60
    Push-Mouse $event
    [void](Wait-Element '^Previous$' 20)
    Start-Sleep 2
} 'reading'
Step '43 the registry is listed, and a key is read' {
    Open-Tab 'Registry'
    [void](Wait-For 'the parts of the registry are listed' { Find-Kind 'TreeItem' 'HKEY_LOCAL_MACHINE' } 60)
    Write-In 'Address' 'HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    Send-Key 0x0D
    # One of the first: only the lines above the details are in the window.
    [void](Wait-Element '^CurrentBuild, Text' 30)
    Start-Sleep 2
} 'reading'
Step '44 the startup apps' { Open-Tab 'Startup apps'; Start-Sleep 2 } 'reading'
Step '44 the scheduled tasks' { Open-Tab 'Scheduled tasks'; Start-Sleep 2 } 'reading'
Step '44 the settings' { Push-Button '^Settings$'; [void](Wait-Element '^Check for updates now$'); Start-Sleep 1 } 'reading'
Step '44 back to the services, and it is still the same app' {
    Send-Key 0x1B; Start-Sleep 1
    Open-Tab 'Services'
    [void](Wait-For 'the services are listed' { Find-Kind 'DataItem' | Select-Object -First 1 } 20)
    Assert 'the app' @(Get-Process 'rsvc-app')[0].Id $first
} 'reading'
# The app follows the theme of Windows while it is open. In a virtual machine only: it is a setting of the user.
Add-Type -Namespace Rsvc -Name Theme -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr first, string second, uint flags, uint wait, out IntPtr result);
'@
function Set-Theme([int]$Light) {
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    foreach ($name in 'AppsUseLightTheme', 'SystemUsesLightTheme') { Set-ItemProperty $key $name $Light -Type DWord }
    $result = [IntPtr]::Zero
    # To every window: WM_SETTINGCHANGE, without waiting for those that do not answer.
    [void][Rsvc.Theme]::SendMessageTimeout([IntPtr]0xFFFF, 0x1A, [IntPtr]::Zero, 'ImmersiveColorSet', 2, 2000, [ref]$result)
    Start-Sleep 3
}
# The first picture of the README: which services use the most memory, with the details of the first one.
Step '44 the services that use the most memory' {
    Push-Button '^List$'
    Push-Mouse (Wait-For 'the column of the memory' { Find-Kind 'DataItem' '^Memory$' | Select-Object -First 1 })
    Start-Sleep 2
    Push-Mouse (Wait-For 'the services that run come first' { Find-Kind 'DataItem' '^[^,]+, Running,' | Sort-Object { $_.Current.BoundingRectangle.Y } | Select-Object -First 1 })
    [void](Wait-Element '^Show in Event logs$' 30)
    Start-Sleep 3
} 'reading'
Step '46 dark, the services that use the most memory' { Set-Theme 0; Start-Sleep 2 } 'reading'
Step '46 light, in groups again' {
    Set-Theme 1
    Push-Button '^Groups$'
    Push-Mouse (Wait-For 'the column of the names' { Find-Kind 'DataItem' '^Name$' | Select-Object -First 1 })
    Start-Sleep 1
} 'reading'
# Also the picture of the README: a preview, never confirmed.
Step '45 a change is only previewed' {
    Select-Entry 'spool' 'Print Spooler'
    [void](Wait-Element '^Show in Event logs$' 30)
    Push-Button '^Stop$'
    [void](Wait-Element '^Stop .*Print Spooler.*\?$')
    Start-Sleep 1
} 'reading'
Step '45 closed without confirming, nothing changed' {
    Send-Key 0x1B
    Wait-For 'the preview is closed' { -not (Find-All '^Stop .*Print Spooler.*\?$') } | Out-Null
    Assert 'the service' (Get-Service 'Spooler').Status 'Running'
    Push-Button '^Clear$'
} 'reading'
Step '46 dark, a change is only previewed' {
    Set-Theme 0
    Select-Entry 'spool' 'Print Spooler'
    [void](Wait-Element '^Show in Event logs$' 30)
    Push-Button '^Stop$'
    [void](Wait-Element '^Stop .*Print Spooler.*\?$')
    Start-Sleep 1
} 'reading'
Step '46 dark, the event logs' {
    Send-Key 0x1B
    Wait-For 'the preview is closed' { -not (Find-All '^Stop .*Print Spooler.*\?$') } | Out-Null
    Push-Button '^Clear$'
    Open-Tab 'Event logs'
    [void](Wait-Element '^Previous$' 20)
    Start-Sleep 2
} 'reading'
Step '46 dark, the registry' {
    Open-Tab 'Registry'
    [void](Wait-Element '^CurrentBuild, Text' 30)
    Start-Sleep 2
} 'reading'
Step '46 light again' {
    Set-Theme 1
    Open-Tab 'Services'
    Start-Sleep 1
    Assert 'the app' @(Get-Process 'rsvc-app')[0].Id $first
} 'reading'
. "$PSScriptRoot\hand-logs.ps1"
