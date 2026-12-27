; The installer, made with Inno Setup 6. Built by tools\installer\build.ps1, which gives AppVersion, Source and Output.
; See docs/distribution.md.

#define Name "RustyServices"

[Setup]
; Never to be changed: Windows recognizes a new version of the same app by this.
AppId={{2A8CB22B-9681-4396-B12D-EEFEE69D37DC}
AppName={#Name}
AppVersion={#AppVersion}
AppVerName={#Name} {#AppVersion}
AppPublisher={#Name}
AppPublisherURL=https://github.com/paulkada-coding/RustyServices
VersionInfoVersion={#AppVersion}
; Only in Program Files, and nobody can choose another folder: elsewhere a normal program could replace the helper, which
; runs with administrator rights.
DefaultDirName={commonpf64}\{#Name}
DisableDirPage=yes
UsePreviousAppDir=no
PrivilegesRequired=admin
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.19041
DisableProgramGroupPage=yes
CloseApplications=yes
RestartApplications=no
UninstallDisplayName={#Name}
; The setup file has the logo, and so has the entry among the installed apps: it comes from the program.
SetupIconFile=..\..\assets\rustyservices.ico
UninstallDisplayIcon={app}\rsvc-app.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
OutputDir={#Output}
OutputBaseFilename={#Name}-{#AppVersion}-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"

[Files]
Source: "{#Source}\rsvc-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\rsvc-helper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\rsvc-launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Output}\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{commonprograms}\{#Name}"; Filename: "{app}\rsvc-app.exe"

[Run]
; As the user who started the installer, never as administrator.
Filename: "{app}\rsvc-app.exe"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
{ Without the page the folder can still be given on the command line. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if CompareText(RemoveBackslashUnlessRoot(WizardDirValue), ExpandConstant('{commonpf64}\{#Name}')) <> 0 then
    Result := '{#Name} can be installed only in Program Files.';
end;

{ Before any file is removed: otherwise Windows would open its consoles with a program that is not there any more. If the
  consoles of Windows cannot be put back, nothing is removed. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
begin
  if Step <> usUninstall then
    Exit;
  if not Exec(ExpandConstant('{app}\rsvc-helper.exe'), '--consoles=none', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
  begin
    SuppressibleMsgBox('The consoles of Windows could not be put back, so {#Name} was not removed. Try again after restarting the PC.', mbError, MB_OK, IDOK);
    Abort;
  end;
  { Left by an update: its last file goes away only when Windows restarts, and would keep the folder here. }
  DelTree(ExpandConstant('{app}\update'), True, True, True);
end;
