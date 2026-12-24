# Functions to use the app through what a screen reader sees, plus the keyboard and the mouse. By itself it does nothing.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -Namespace Rsvc -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PrintWindow(System.IntPtr window, System.IntPtr target, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool ScreenToClient(System.IntPtr window, ref Point point);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool PostMessage(System.IntPtr window, uint message, System.IntPtr w, System.IntPtr l);
public struct Point { public int X, Y; }
public struct Rect { public int Left, Top, Right, Bottom; }
'@
[void][Rsvc.Window]::SetProcessDPIAware()

function Wait-For([string]$What, [scriptblock]$Condition, [int]$Seconds = 15) {
    $end = (Get-Date).AddSeconds($Seconds)
    do {
        $found = & $Condition
        if ($found) { return $found }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $end)
    throw "It did not happen in $Seconds s: $What"
}

function Start-App([string]$Path) {
    $script:app = Start-Process $Path -PassThru
    [void](Wait-For 'the window opens' { $script:app.Refresh(); $script:app.MainWindowHandle -ne 0 } 60)
    $script:window = $script:app.MainWindowHandle
    $script:root = [Windows.Automation.AutomationElement]::FromHandle($script:window)
    # The first request switches accessibility on.
    [void](Find-All '.')
    [void](Wait-For 'the list is read' { Find-All '^Everything read at' } 240)
}

# Everything in the window whose name matches.
function Find-All([string]$Pattern) {
    foreach ($element in $script:root.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)) {
        try { if ($element.Current.Name -match $Pattern) { $element } } catch [Windows.Automation.ElementNotAvailableException] { }
    }
}

function Wait-Element([string]$Pattern, [int]$Seconds = 15) {
    Wait-For "'$Pattern' is on the screen" { Find-All $Pattern | Select-Object -First 1 } $Seconds
}

# Presses the last button with this name: a dialog comes after what is behind it.
function Push-Button([string]$Pattern) {
    $button = Wait-For "the button '$Pattern' can be pressed" {
        Find-All $Pattern | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'Button|MenuItem' -and $_.Current.IsEnabled } | Select-Object -Last 1
    }
    $way = $null
    # A button that opens a menu is not "invoked".
    if ($button.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$way)) { $way.Invoke() }
    elseif ($button.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$way)) { $way.Expand() }
    else { Push-Mouse $button }
}

function Push-Mouse($Element) {
    $box = $Element.Current.BoundingRectangle
    $point = New-Object Rsvc.Window+Point -Property @{ X = [int]($box.X + $box.Width / 2); Y = [int]($box.Y + $box.Height / 2) }
    [void][Rsvc.Window]::ScreenToClient($script:window, [ref]$point)
    $where = [IntPtr]($point.Y * 65536 + $point.X)
    foreach ($message in 0x200, 0x201, 0x202) { # move, press, release
        [void][Rsvc.Window]::PostMessage($script:window, $message, [IntPtr][int]($message -eq 0x201), $where)
        Start-Sleep -Milliseconds 60
    }
}

function Send-Key([int]$Code) {
    [void][Rsvc.Window]::PostMessage($script:window, 0x100, [IntPtr]$Code, [IntPtr]1)
    [void][Rsvc.Window]::PostMessage($script:window, 0x101, [IntPtr]$Code, [IntPtr]0xC0000001L)
}

# 'Services' or 'Scheduled tasks'.
function Open-Tab([string]$Name) {
    Push-Mouse (Wait-For "the tab '$Name'" { Find-All "^$Name, " | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'TabItem' } | Select-Object -First 1 })
    Start-Sleep -Milliseconds 500
}

# Searches for some words in the open tab and selects the entry with this name.
function Select-Entry([string]$Words, [string]$Name) {
    # Not with Esc: when there is nothing to clear, it closes the details.
    if (Find-All '^Clear$') { Push-Button '^Clear$'; Start-Sleep -Milliseconds 300 }
    foreach ($letter in $Words.ToUpper().ToCharArray()) { Send-Key ([int]$letter) }
    $row = Wait-For "'$Name' is in the list" { Find-All "^$([regex]::Escape($Name))$" | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'DataItem' } | Select-Object -First 1 }
    Push-Mouse $row
    Start-Sleep -Milliseconds 500
}

function Save-Picture([string]$File) {
    $box = New-Object Rsvc.Window+Rect
    [void][Rsvc.Window]::GetWindowRect($script:window, [ref]$box)
    $image = New-Object Drawing.Bitmap ($box.Right - $box.Left), ($box.Bottom - $box.Top)
    $canvas = [Drawing.Graphics]::FromImage($image)
    $target = $canvas.GetHdc()
    [void][Rsvc.Window]::PrintWindow($script:window, $target, 2)
    $canvas.ReleaseHdc($target)
    $image.Save($File)
    $canvas.Dispose(); $image.Dispose()
}
