; Compiled by ../build.ps1, which passes AppVersion (from Cargo.toml), AppExe (the built exe) and
; Notices (the folder with the generated license notices).
#define AppName "Balkan Radio"
#define ExeName "balkan-radio.exe"

[Setup]
AppId={{6E0B7C52-3D0F-4B5B-9C7E-2F1A84D6B913}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=BeliVukOF
AppPublisherURL=https://github.com/BeliVukOF/BalkanRadio-Desktop
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\{#AppName}
PrivilegesRequired=admin
; Only the uninstaller touches %APPDATA%, and only after asking.
UsedUserAreasWarning=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
WizardSmallImageFile=..\assets\icon.png
WizardSmallImageFileDynamicDark=..\assets\icon.png
WizardStyle=modern dynamic
UninstallDisplayIcon={app}\{#ExeName}
Compression=lzma2/max
SolidCompression=yes
; "force" also replaces an app that ignores the close request, so upgrades never need a reboot.
CloseApplications=force
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=BalkanRadio-Setup-{#AppVersion}

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
en.NoMediaFoundation=This edition of Windows (N) has no media components, so Balkan Radio cannot play sound yet.%n%nInstall the free Media Feature Pack from Microsoft: open Windows Settings, search for "Optional features", choose "View features" or "Add a feature", and add "Media Feature Pack". Then restart the PC.%n%nSetup will now continue.
en.DeleteData=Also delete your Balkan Radio favorites and settings?

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "{#ExeName}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Notices}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; The app sets the same AppUserModelID, which gives the media overlay its name and icon.
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#ExeName}"; AppUserModelID: "BeliVukOF.BalkanRadio"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#ExeName}"; AppUserModelID: "BeliVukOF.BalkanRadio"; Tasks: desktopicon

[Run]
Filename: "{app}\{#ExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; An update started by the app opens the new version again, without administrator rights.
Filename: "{app}\{#ExeName}"; Flags: nowait runasoriginaluser; Check: StartedByApp

[Code]
function InitializeSetup: Boolean;
begin
  if not FileExists(ExpandConstant('{sys}\mfplat.dll')) then
    SuppressibleMsgBox(CustomMessage('NoMediaFoundation'), mbInformation, MB_OK, IDOK);
  Result := True;
end;

{ For the uninstaller, which has no Restart Manager, and for updates. Matching by path leaves other copies of the app alone. }
procedure CloseRunningApp;
var
  Path, Args: String;
  Wmi, Processes: Variant;
  Attempt, I, Code: Integer;
begin
  Path := ExpandConstant('{app}\{#ExeName}');
  StringChangeEx(Path, '\', '\\', True);
  StringChangeEx(Path, '''', '\''', True);
  Wmi := CreateOleObject('WbemScripting.SWbemLocator');
  Wmi := Wmi.ConnectServer('.', 'root\cimv2');
  for Attempt := 1 to 20 do
  begin
    Processes := Wmi.ExecQuery(
      'SELECT ProcessId FROM Win32_Process WHERE ExecutablePath = ''' + Path + '''');
    if Processes.Count = 0 then
      Exit;
    for I := 0 to Processes.Count - 1 do
    begin
      Args := '/PID ' + IntToStr(Processes.ItemIndex(I).ProcessId);
      if Attempt > 10 then
        Args := Args + ' /F';
      Exec(ExpandConstant('{sys}\taskkill.exe'), Args, '', SW_HIDE, ewWaitUntilTerminated, Code);
    end;
    Sleep(300);
  end;
end;

function StartedByApp: Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCH|0}') = '1';
end;

{ Closes the app the normal way, so the sound fades and the window size is saved. Setup's own
  check still handles whatever stays open. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if StartedByApp then
  try
    CloseRunningApp;
  except
    Log('Could not close the app: ' + GetExceptionMessage);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep = usUninstall then
  try
    CloseRunningApp;
  except
    Log('Could not close the app: ' + GetExceptionMessage);
  end;
  Data := ExpandConstant('{userappdata}\BalkanRadio');
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent and DirExists(Data) then
    if MsgBox(CustomMessage('DeleteData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(Data, True, True, True);
end;
