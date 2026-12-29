# Functions to use the app through what a screen reader sees, plus the keyboard and the mouse. By itself it does nothing.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms
Add-Type -Namespace Rsvc -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PrintWindow(System.IntPtr window, System.IntPtr target, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool ScreenToClient(System.IntPtr window, ref Point point);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool PostMessage(System.IntPtr window, uint message, System.IntPtr w, System.IntPtr l);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindow(string kind, string title);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr window);
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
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
    foreach ($attempt in 1..3) {
        $script:app = Start-Process $Path -PassThru
        [void](Wait-For 'the window opens' { $script:app.Refresh(); $script:app.MainWindowHandle -ne 0 } 60)
        $script:window = $script:app.MainWindowHandle
        # Whoever looks inside a window that has just been born finds nothing, and Windows remembers that answer for the
        # program that asked. The others see everything.
        Start-Sleep 3
        $script:root = [Windows.Automation.AutomationElement]::FromHandle($script:window)
        try { [void](Wait-For 'something is in the window' { Find-All '.' } 20); break }
        catch { if ($attempt -eq 3) { throw }; Stop-Process $script:app; $script:app.WaitForExit() }
    }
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
function Push-Button([string]$Pattern, [string]$Kind = 'Button|MenuItem') {
    $button = Wait-For "the button '$Pattern' can be pressed" {
        Find-All $Pattern | Where-Object { $_.Current.ControlType.ProgrammaticName -match $Kind -and $_.Current.IsEnabled } | Select-Object -Last 1
    }
    $way = $null
    # A button that opens a menu is not "invoked".
    if ($button.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$way)) { $way.Invoke() }
    elseif ($button.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$way)) { $way.Expand() }
    else { Push-Mouse $button }
}

function Push-Mouse($Element, [switch]$Right) {
    $box = $Element.Current.BoundingRectangle
    $point = New-Object Rsvc.Window+Point -Property @{ X = [int]($box.X + $box.Width / 2); Y = [int]($box.Y + $box.Height / 2) }
    [void][Rsvc.Window]::ScreenToClient($script:window, [ref]$point)
    $where = [IntPtr]($point.Y * 65536 + $point.X)
    $press, $release, $held = if ($Right) { 0x204, 0x205, 2 } else { 0x201, 0x202, 1 }
    foreach ($message in 0x200, $press, $release) {
        [void][Rsvc.Window]::PostMessage($script:window, $message, [IntPtr]$(if ($message -eq $press) { $held } else { 0 }), $where)
        Start-Sleep -Milliseconds 60
    }
}

function Send-Key([int]$Code) {
    [void][Rsvc.Window]::PostMessage($script:window, 0x100, [IntPtr]$Code, [IntPtr]1)
    [void][Rsvc.Window]::PostMessage($script:window, 0x101, [IntPtr]$Code, [IntPtr]0xC0000001L)
}

# Replaces what is written in the box with this name.
function Write-In([string]$Name, [string]$Text) {
    Push-Mouse (Wait-For "it can be written in '$Name'" { Find-All "^$Name$" | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'Edit' } | Select-Object -Last 1 })
    Start-Sleep -Milliseconds 300
    Send-Key 0x23 # End
    foreach ($letter in 1..80) { Send-Key 0x08 }
    # Characters and not keys: they do not depend on the keyboard, nor on which keys are held.
    foreach ($letter in $Text.ToCharArray()) { [void][Rsvc.Window]::PostMessage($script:window, 0x102, [IntPtr][int]$letter, [IntPtr]1) }
    Start-Sleep -Milliseconds 500
}

# 'Services', 'Scheduled tasks' or 'Startup apps'.
function Open-Tab([string]$Name) {
    Push-Mouse (Wait-For "the tab '$Name'" { Find-All "^$Name(,|$)" | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'TabItem' } | Select-Object -First 1 })
    Start-Sleep -Milliseconds 500
}

# Searches for some words in the open tab and selects the entry with this name.
function Select-Entry([string]$Words, [string]$Name, [switch]$Right) {
    # Not with Esc: when there is nothing to clear, it closes the details.
    if (Find-All '^Clear$') { Push-Button '^Clear$'; Wait-For 'the search is empty' { -not (Find-All '^Clear$') } | Out-Null }
    foreach ($letter in $Words.ToUpper().ToCharArray()) { Send-Key ([int]$letter) }
    $find = { Find-All "^$([regex]::Escape($Name))$" | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'DataItem' } | Select-Object -First 1 }
    # The rows move while the list is being filtered, and the mouse would press another one.
    $row = Wait-For "'$Name' is in the list, and does not move" {
        $first = & $find
        if (-not $first) { return }
        $place = $first.Current.BoundingRectangle
        Start-Sleep -Milliseconds 600
        $second = & $find
        if ($second -and $second.Current.BoundingRectangle -eq $place) { $second }
    }
    Push-Mouse $row -Right:$Right
    Start-Sleep -Milliseconds 500
}

# Answers the question that the helper asks in its own window. $Picture: where to save how it looks.
function Answer-Question([bool]$Yes, [string]$Picture) {
    $question = Wait-For 'the question of the helper' { $found = [Rsvc.Window]::FindWindow('#32770', 'RustyWinAdmin'); if ($found -ne 0) { $found } } 30
    Start-Sleep -Milliseconds 500
    if ($Picture) { Save-Screen $Picture }
    [void][Rsvc.Window]::PostMessage($question, 0x111, [IntPtr]$(if ($Yes) { 6 } else { 7 }), [IntPtr]0)
}

# Writes in the window where Windows asks for a password, which opens with the cursor in the right place. Its content
# cannot be read by other programs. An empty text cancels.
# A $null would become an empty title, which this window has only while it opens.
$any = [NullString]::Value
function Answer-Password([string]$Password, [string]$Picture) {
    $request = Wait-For 'Windows asks for the password' { $found = [Rsvc.Window]::FindWindow('Credential Dialog Xaml Host', $any); if ($found -ne 0) { $found } } 30
    Start-Sleep 2 # it slides in
    if ($Picture) { Save-Screen $Picture }
    # The user would not see it. It is answered anyway, to go on with the other tests.
    $hidden = [Rsvc.Window]::GetForegroundWindow() -eq $script:window
    [void][Rsvc.Window]::SetForegroundWindow($request)
    Wait-For 'the request is in front' { [Rsvc.Window]::GetForegroundWindow() -eq $request } | Out-Null
    [Windows.Forms.SendKeys]::SendWait($(if ($Password) { "$Password{ENTER}" } else { '{ESC}' }))
    Wait-For 'the request closes' { [Rsvc.Window]::FindWindow('Credential Dialog Xaml Host', $any) -ne $request } | Out-Null
    if ($hidden) { $script:hiddenRequests++ }
}

# What the user sees, with every window.
function Save-Screen([string]$File) {
    $box = [Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object Drawing.Bitmap $box.Width, $box.Height
    $canvas = [Drawing.Graphics]::FromImage($image)
    try { $canvas.CopyFromScreen($box.Location, [Drawing.Point]::Empty, $box.Size); $image.Save($File) }
    catch { "        (no picture of the screen: $_)" }
    $canvas.Dispose(); $image.Dispose()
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

# Waits for the preview, then presses its button.
function Confirm-Preview([string]$Title, [string]$Button) {
    [void](Wait-Element $Title)
    Start-Sleep -Milliseconds 700 # it slides in
    Push-Button "^$Button$"
    Start-Sleep -Milliseconds 800 # it fades out, and until then it takes what is pressed behind it
}
function Undo-Change([string]$Name) { Push-Button "^Undo the change to $([regex]::Escape($Name))$" }
function Get-Task([string]$Name, [string]$Folder = '\') { Get-ScheduledTask -TaskPath $Folder -TaskName $Name -ErrorAction SilentlyContinue }
# From the menu with this name.
function Set-Choice([string]$Menu, [string]$Choice) {
    Push-Button "^${Menu}: "
    Push-Button "^$Choice$" 'MenuItem'
    [void](Wait-Element "^${Menu}: $Choice$")
    Start-Sleep -Milliseconds 300
}
# From the button to the preview, without confirming it. $Start: the choices about its start. The usual date is far away, so it never
# starts by itself.
function Write-Task([string]$Name, [string]$Account, [string]$Arguments = '-n 1 127.0.0.1', [scriptblock]$Start = { Write-In 'Day' '2035-03-01' }) {
    Push-Button '^New task'
    # Only the form has this button: its title is also the name of the button that opens it.
    [void](Wait-Element '^Continue$')
    Start-Sleep -Milliseconds 700
    Write-In 'Name' $Name
    if ($Account) { Set-Choice 'Runs as' $Account }
    Open-Tab 'Program'
    Write-In 'Program' "$env:SystemRoot\System32\PING.EXE"
    Write-In 'Arguments' $Arguments
    Open-Tab 'Starts'
    Push-Button '^Add a start$'
    & $Start | Out-Null
    Push-Button '^Continue'
    [void](Wait-Element "^Create .*$Name.*\?$")
}
function New-Task([string]$Name, [string]$Account, [string]$Arguments = '-n 1 127.0.0.1', [scriptblock]$Start = { Write-In 'Day' '2035-03-01' }) {
    Write-Task $Name $Account $Arguments $Start
    Confirm-Preview "^Create .*$Name.*\?$" 'Create'
}
# From the selected task to the preview, with other arguments.
function Edit-Task([string]$Name, [string]$Arguments) {
    Push-Button '^Edit(?! this)'
    [void](Wait-Element "^Edit .$Name.$")
    Start-Sleep -Milliseconds 700
    Open-Tab 'Program'
    Write-In 'Arguments' $Arguments
    Push-Button '^Continue'
    [void](Wait-Element '^Save the changes to .*\?$')
}
