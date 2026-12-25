# The part of hand.ps1, which runs it, about unlocking the administrator rights from the status bar: from 24 to 32 of
# docs/vm-tests.md. By itself it does nothing. The names of the button go on with its hint.

$isUnlocked, $isLocked = '^Administrator\. .*or close the app', '^Standard\.'

function Get-Helper { @(Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) }
function Unlock-App([string]$Picture) {
    Push-Button $isLocked
    Answer-Prompt $true $Picture
    [void](Wait-Element $isUnlocked)
    Assert 'the helpers' (Get-Helper).Count 1
}
# It is, unless the step before failed.
function Confirm-Unlocked { if (-not (Find-All $isUnlocked)) { Unlock-App } }
function Lock-App {
    Push-Button '^Administrator\.'
    [void](Wait-Element $isLocked)
    Assert 'the helpers' (Get-Helper).Count 0
}
# Two changes. If Windows asks for permission they do not end.
function Test-WithoutPrompt {
    $helper = (Get-Helper).Id
    Select-Entry 'rsvc' $base
    Push-Button '^Start type$'
    Push-Button '^Disable$'
    Expect-Outcome 'done' { Confirm-Preview '^Disable .*base.*\?$' 'Disable' }
    Assert 'the start type' (Get-Setup 'rsvc-test-base').StartMode 'Disabled'
    Expect-Outcome 'done' { Undo-Change $base; Confirm-Preview '^Set .*base.* to manual\?$' 'Set to manual' }
    Assert 'the start type' (Get-Setup 'rsvc-test-base').StartMode 'Manual'
    Assert 'the helper' (Get-Helper).Id $helper
}

if ($As -eq 'standard') {
    Step '31 unlock with the password of an administrator, and lock' {
        Close-App; Open-App
        Unlock-App 'prompt-to-unlock-for-a-standard-user'
        Test-WithoutPrompt
        Lock-App
    }
    return
}

Step '26 refuse to unlock' {
    Close-App; Open-App
    Push-Button $isLocked
    Wait-For 'Windows asks for permission' { Test-Prompt } 60 | Out-Null
    [void](Wait-Element '^Asking')
    Answer-Prompt $false
    [void](Wait-Element $isLocked)
    Assert 'the helpers' (Get-Helper).Count 0
    if (Find-All 'rights were not obtained') { throw 'there is a message' }
}
Step '24 unlock, and two changes without another prompt' {
    Unlock-App 'prompt-to-unlock'
    Ask-Host 'picture unlocked'
    Test-WithoutPrompt
}
Step '30 the question about an account is asked also while unlocked' {
    Confirm-Unlocked
    Select-Entry 'rsvc' $base
    Choose-Account 'Local System' 'Local Service'
    Wait-InFront 'the question' $question 'question-while-unlocked'
    Ask-Host 'keys alt n'
    [void](Wait-Element 'It was not confirmed')
    Assert 'the account' (Get-Setup 'rsvc-test-base').StartName 'LocalSystem'
    [void](Wait-Element $isUnlocked)
}
Step '29 lock while a service is stopping' {
    Confirm-Unlocked
    $helper = (Get-Helper).Id
    Select-Entry 'rsvc' $slow
    Push-Button '^Start$'
    Expect-Outcome 'done' { Confirm-Preview '^Start .*slow.*\?$' 'Start' }
    Wait-Service 'rsvc-test-slow' 'Running'
    Push-Button '^Stop$'
    Confirm-Preview '^Stop .*slow.*\?$' 'Stop'
    Wait-Service 'rsvc-test-slow' 'StopPending'
    Push-Button '^Administrator\.'
    [void](Wait-Element '^Administrator\. .*as soon as the change')
    Assert 'the helper' (Get-Helper).Id $helper
    [void](Wait-Element $isLocked 100)
    Assert 'the helpers' (Get-Helper).Count 0
    Wait-Service 'rsvc-test-slow' 'Stopped' 100
}
Step '25 after locking, the next change asks for permission' {
    Select-Entry 'rsvc' $base
    Push-Button '^Start type$'
    Push-Button '^Disable$'
    Expect-Outcome 'done' { Confirm-Preview '^Disable .*base.*\?$' 'Disable'; Answer-Prompt $true }
    [void](Wait-Element '^Administrator\. .*5 minutes')
    Expect-Outcome 'done' { Undo-Change $base; Confirm-Preview '^Set .*base.* to manual\?$' 'Set to manual' }
    Lock-App
}
Step '28 somebody ends the helper' {
    Unlock-App
    # Only an administrator can.
    Ask-Host "run powershell -w hidden -c `"Start-Process taskkill '/f /im rsvc-helper.exe' -Verb RunAs`""
    Answer-Prompt $true
    [void](Wait-Element $isLocked)
    [void](Wait-Element 'administrator rights has ended')
}
Step '32 close the app while it is unlocked' {
    Unlock-App
    Close-App # it waits for the end of the helper
    Open-App
    [void](Wait-Element $isLocked)
}
