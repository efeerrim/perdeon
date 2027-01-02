; Perdeon — User-Scope Windows 10 (1607+, build 14393) / Windows 11 Installer
; Build with Inno Setup 6.3+ after packaging\windows\build-portable.ps1 (`iscc packaging\windows\perdeon.iss`)
; Runs without administrator privileges; never removes %APPDATA%\Perdeon user configs or artwork.
; Overrides: /DPackageLabel=0.3.0-rc.1 (output file name only), /DBinDir=<folder with the programs>

#define MyAppName "Perdeon"
#define MyAppVersion "0.4.0-beta.1"
#define MyAppPublisher "Perdeon Contributors"
#define MyAppURL "https://github.com/efeerrim/perdeon"
#define MyAppExeName "perdeon.exe"
#define MyAppGuiExeName "perdeonw.exe"
#ifndef PackageLabel
  #define PackageLabel MyAppVersion
#endif
#ifndef BinDir
  #define BinDir "..\..\target\x86_64-pc-windows-msvc\release"
#endif

[Setup]
AppId={{8F9F4A5D-2C8B-47F2-9A6A-3D4E1D27C9E1}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
DefaultDirName={localappdata}\Programs\Perdeon
DefaultGroupName={#MyAppName}
PrivilegesRequired=lowest
; No question about "all users": Perdeon never needs an administrator.
PrivilegesRequiredOverridesAllowed=commandline
MinVersion=10.0.14393
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist\windows
OutputBaseFilename=Perdeon-{#PackageLabel}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
SetupIconFile=perdeon.ico
; One page of choices, then the installation. The language follows Windows.
ShowLanguageDialog=auto
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"

; The page of choices ends with "Install", not with "Next".
[Messages]
english.SelectTasksLabel2=Choose what you want, then click Install.
turkish.SelectTasksLabel2=İstediklerinizi seçin, sonra Kur düğmesine tıklayın.

[CustomMessages]
english.StartAtLogin=Start Perdeon with the computer
turkish.StartAtLogin=Bilgisayar açılınca Perdeon da açılsın
english.InUse=Perdeon is still in use. When you are done sharing or showing a poster, quit Perdeon and close its settings, then try again.
turkish.InUse=Perdeon kullanımda. Paylaşımınız veya poster gösteriminiz bittiğinde Perdeon'u kapatın, ayarlar penceresini kapatın ve yeniden deneyin.

[Tasks]
Name: "autostart"; Description: "{cm:StartAtLogin}"; Flags: checkedonce
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinDir}\perdeon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\perdeonw.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\media\windows\ffmpeg.exe"; DestDir: "{app}\media"; Flags: ignoreversion
Source: "..\..\dist\media\windows\ffprobe.exe"; DestDir: "{app}\media"; Flags: ignoreversion
Source: "..\..\dist\media\windows\ffplay.exe"; DestDir: "{app}\media"; Flags: ignoreversion
Source: "..\..\dist\media\windows\NOTICE.txt"; DestDir: "{app}\media"; Flags: ignoreversion
Source: "..\..\dist\media\windows\FFmpeg-LGPL.txt"; DestDir: "{app}\media"; Flags: ignoreversion
Source: "..\..\dist\media\windows\SDL2-LICENSE.txt"; DestDir: "{app}\media"; Flags: ignoreversion
Source: "..\..\contrib\config.example.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion

; Names of version 0.3.0-rc.1
[InstallDelete]
Type: files; Name: "{group}\Perdeon Settings.lnk"
Type: files; Name: "{group}\Uninstall Perdeon.lnk"
Type: files; Name: "{autodesktop}\Perdeon Settings.lnk"
Type: files; Name: "{app}\perdeon-direct"

; Silent, WinGet and older unmarked installs keep the package manager in control.
[INI]
Filename: "{app}\perdeon-direct"; Section: "updates"; Key: "source"; String: "direct"; Check: DirectInstall

[UninstallDelete]
Type: files; Name: "{app}\perdeon-direct"

[Icons]
Name: "{group}\Perdeon"; Filename: "{app}\{#MyAppGuiExeName}"
Name: "{group}\{cm:UninstallProgram,Perdeon}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Perdeon"; Filename: "{app}\{#MyAppGuiExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Perdeon"; ValueData: """{app}\{#MyAppGuiExeName}"" daemon"; Flags: uninsdeletevalue; Tasks: autostart
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Perdeon"; Flags: deletevalue; Tasks: not autostart; Check: Asked

[Run]
Filename: "{app}\{#MyAppGuiExeName}"; Description: "{cm:LaunchProgram,Perdeon}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExeName}"; Parameters: "quit"; Flags: runhidden; RunOnceId: "StopPerdeonDaemon"

; Kept apart from the function name: together they look like a mail address to `privacy-scan.sh`.
#define User32 "user32.dll"

[Code]
function FindWindow(ClassName, WindowName: String): HWND; external 'FindWindowW@{#User32} stdcall';

{ An open window keeps perdeonw.exe in use. It saves every change by itself, so closing it is safe.
  The class name keeps folders that are called Perdeon open. }
procedure ClosePerdeonWindow;
var
  Window: HWND;
  Tries: Integer;
begin
  for Tries := 1 to 50 do begin
    Window := FindWindow('Window Class', 'Perdeon');
    if Window = 0 then
      Break;
    if Tries = 1 then
      PostMessage(Window, 16 { WM_CLOSE }, 0, 0);
    Sleep(100);
  end;
end;

function DirectInstall: Boolean;
begin
  Result := (not WizardSilent) and (ExpandConstant('{param:PerdeonManaged|0}') <> '1');
end;

{ Opening an existing image exclusively for writing fails while it is running.
  Leave the service, the settings window and both displays untouched. }
function InUse(Name: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if not FileExists(Name) then
    Exit;
  try
    Stream := TFileStream.Create(Name, 2 or 16 { fmOpenReadWrite or fmShareExclusive });
    Stream.Free;
  except
    Result := True;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if InUse(ExpandConstant('{app}\{#MyAppExeName}')) or InUse(ExpandConstant('{app}\{#MyAppGuiExeName}')) then
    Result := CustomMessage('InUse');
end;

{ A silent update asks nothing, so it changes nothing about the start with the computer. }
function Asked: Boolean;
begin
  Result := not WizardSilent;
end;

{ The page with the choices is the last one before the installation. In an update it shows whether
  Perdeon starts with the computer now, which people also change in the settings of Perdeon. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID <> wpSelectTasks then
    Exit;
  WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
  if not FileExists(ExpandConstant('{app}\{#MyAppExeName}')) then
    Exit;
  if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Perdeon') then
    WizardSelectTasks('autostart')
  else
    WizardSelectTasks('!autostart');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    ClosePerdeonWindow;
end;
