; Grif installer (Inno Setup 6). Built by scripts/package-windows.ps1, which passes:
;   /DAppVersion=0.1.0  /DAppVersionNumeric=0.1.0  /DSourceDir=<folder with the files>
;   /DOutputDir=<where the setup goes>  /DIconFile=<grif.ico>
;
; Installs for the current user only (no administrator rights), in
; %LOCALAPPDATA%\Programs\Grif, with a Start menu shortcut.
;
; The app updates itself by running a newer setup with
;   /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /relaunch=1
; (src/update.blood): the same tasks as before, and Grif starts
; again after.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppVersionNumeric
  #define AppVersionNumeric "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\stage"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif
#ifndef IconFile
  #define IconFile "..\..\assets\grif.ico"
#endif

[Setup]
; Never change AppId: it is how upgrades and the uninstaller find this installation.
AppId={{04A7CE51-5B33-4468-B1F8-CF891D0C272B}
AppName=Grif
AppVersion={#AppVersion}
AppVerName=Grif {#AppVersion}
AppPublisher=Grif contributors
VersionInfoVersion={#AppVersionNumeric}
VersionInfoCompany=Grif contributors
VersionInfoDescription=Grif Setup
VersionInfoCopyright=Copyright (c) 2026 Grif contributors
DefaultDirName={autopf}\Grif
DefaultGroupName=Grif
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
; x64 only (ARM64 is untested). Windows 10 version 2004 (build 19041) is the floor: Windows
; Graphics Capture's cursor setting and WDA_EXCLUDEFROMCAPTURE, which keeps the recording
; controls out of the GIF, need it. Runtime validation so far covers Windows 11 x64 only.
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.19041
OutputDir={#OutputDir}
OutputBaseFilename=Grif-{#AppVersion}-windows-x64-setup
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\grif.exe
UninstallDisplayName=Grif
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Files in use are handled in [Code]: only this installation's processes are stopped.
CloseApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
english.StartWithWindows=Start Grif with Windows
english.LaunchNow=Start Grif now (Ctrl+Alt+G records a region)
english.ShortcutComment=Record a screen region as a GIF

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "{cm:StartWithWindows}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\grif.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\Inter-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Grif"; Filename: "{app}\grif.exe"; WorkingDir: "{app}"; Comment: "{cm:ShortcutComment}"
Name: "{autodesktop}\Grif"; Filename: "{app}\grif.exe"; WorkingDir: "{app}"; Comment: "{cm:ShortcutComment}"; Tasks: desktopicon

[Registry]
; Start with Windows; Settings' "Start with Windows" switch writes the same value.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Grif"; ValueData: """{app}\grif.exe"""; Tasks: autostart; Flags: uninsdeletevalue
; Removed on uninstall even when set later from the app.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Grif"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\grif.exe"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent
; An update from the app itself (/relaunch=1, silent): start again where the user left off.
Filename: "{app}\grif.exe"; Flags: nowait; Check: Relaunch

[UninstallRun]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""Get-Process grif -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{app}\*' }} | Stop-Process -Force"""; Flags: runhidden waituntilterminated; RunOnceId: "StopGrif"

[Code]
// The app asks for this when it updates itself (src/update.blood).
function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;

// Closes a running Grif from this installation before its files are replaced: first it is asked
// (grif://quit reaches the running copy, which closes as from its tray), and what still runs
// after 5 seconds is stopped. Another copy (a development build) is left alone.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  Mine: String;
begin
  if FileExists(ExpandConstant('{app}\grif.exe')) then
    Exec(ExpandConstant('{app}\grif.exe'), 'grif://quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Mine := 'Get-Process grif -ErrorAction SilentlyContinue | Where-Object { $_.Path -like ''' + ExpandConstant('{app}') + '\*'' }';
  Exec('powershell.exe',
    '-NoProfile -ExecutionPolicy Bypass -Command "' + Mine + ' | Wait-Process -Timeout 5 -ErrorAction SilentlyContinue; ' + Mine + ' | Stop-Process -Force"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := '';
end;
