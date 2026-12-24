# Measures the app from the outside: memory, CPU while visible and minimized, and what a screen reader finds.
# Close other heavy programs first, and do not touch the window while it runs (about 45 seconds).
#
#   cargo build --release -p rsvc-app
#   powershell -ExecutionPolicy Bypass -File tools\measure.ps1
param(
    [string]$App = "$PSScriptRoot\..\target\release\rsvc-app.exe",
    [int]$Seconds = 10
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Rsvc -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindowAsync(System.IntPtr window, int command);
'@

function Measure-Usage([string]$Label) {
    $before = (Get-Process -Id $process.Id).TotalProcessorTime.TotalMilliseconds
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $used = (Get-Process -Id $process.Id).TotalProcessorTime.TotalMilliseconds - $before
    $ofOneCore = 100 * $used / $clock.Elapsed.TotalMilliseconds
    $private = (Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($process.Id)").WorkingSetPrivate
    '{0,-10} CPU {1:N2}% of the PC ({2:N2}% of one core), private memory {3:N0} MB' -f `
        $Label, ($ofOneCore / [Environment]::ProcessorCount), $ofOneCore, ($private / 1MB)
}

$process = Start-Process -FilePath $App -PassThru
try {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($process.MainWindowHandle -eq 0 -and $clock.Elapsed.TotalSeconds -lt 15) {
        Start-Sleep -Milliseconds 10
        $process.Refresh()
    }
    if ($process.MainWindowHandle -eq 0) { throw 'The window did not appear.' }
    'window created after {0:N0} ms' -f $clock.Elapsed.TotalMilliseconds
    $window = $process.MainWindowHandle
    Start-Sleep -Seconds 4

    Measure-Usage 'visible'
    [void][Rsvc.Native]::ShowWindowAsync($window, 6)  # minimize
    Start-Sleep -Seconds 2
    Measure-Usage 'minimized'
    [void][Rsvc.Native]::ShowWindowAsync($window, 9)  # restore
    Start-Sleep -Seconds 2

    $root = [Windows.Automation.AutomationElement]::FromHandle($window)
    $everything = [Windows.Automation.Condition]::TrueCondition
    $scope = [Windows.Automation.TreeScope]::Descendants
    [void]$root.FindAll($scope, $everything)          # the first request switches accessibility on
    Start-Sleep -Seconds 2
    $elements = $root.FindAll($scope, $everything)
    "accessibility: $($elements.Count) elements"
    $elements | ForEach-Object {
        [pscustomobject]@{ Type = $_.Current.ControlType.ProgrammaticName -replace '^ControlType\.'; Name = $_.Current.Name }
    } | Group-Object Type | Sort-Object Count -Descending | ForEach-Object {
        $names = ($_.Group | Where-Object Name | Select-Object -First 3 -ExpandProperty Name) -join ' | '
        '  {0,4} {1,-12} {2}' -f $_.Count, $_.Name, $names
    }
}
finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id }
}
