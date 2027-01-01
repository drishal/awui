; awui's Windows installer (Inno Setup 7), built by scripts/package-windows.mjs.
;
; It only puts files in place, for this account alone, so it never asks for an administrator. One page, then awui opens
; and asks its own two questions there (which agents, and how it should look): those belong to awui, which can show
; them again, and not to a wizard that runs once. Somebody who wants only the commands says so under Advanced.
;
; Settings and chats live in %APPDATA%\awui and %LOCALAPPDATA%\awui. Neither an update nor an uninstall touches them.
;
; From package-windows.mjs: Version, Numeric (four numbers, which Windows compares), Files (the staged programs), Out.

#define Id "{7B0F4C1E-52B0-4B0C-9C55-7A5B6D6E2F41}"

[Setup]
AppId={{#Id}
AppName=awui
AppVersion={#Version}
AppVerName=awui {#Version}
AppPublisher=awui
AppPublisherURL=https://github.com/drishal/awui
AppSupportURL=https://github.com/drishal/awui/issues
VersionInfoVersion={#Numeric}
OutputDir={#Out}
OutputBaseFilename=awui-{#Version}-windows-x64-setup
SetupIconFile=..\..\crates\awui-rune\assets\awui.ico
WizardSmallImageFile=..\..\crates\awui-rune\assets\icon.png
UninstallDisplayName=awui
UninstallDisplayIcon={app}\awui.exe
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DefaultDirName={localappdata}\Programs\awui
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=yes
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
ChangesEnvironment=yes
; [Code] asks about an open awui itself: Setup's own page for it looks like an error and lists programs.
CloseApplications=no
RestartApplications=no

[Messages]
SetupAppTitle=Install awui
SetupWindowTitle=Install awui
WizardSelectTasks=Install awui
SelectTasksDesc=One place for the coding agents on this computer.
SelectTasksLabel2=awui opens when it is installed and asks which agents you use. Change them any time in Settings.
FinishedHeadingLabel=awui is installed
FinishedLabelNoIcons=To start it, run "awui" in a new terminal and open the address it prints.%n%nawui asks which agents you use the first time. You can change them any time in Settings, under Agents.
FinishedLabel=To start it, run "awui" in a new terminal and open the address it prints.%n%nawui asks which agents you use the first time. You can change them any time in Settings, under Agents.
ClickFinish=
ConfirmUninstall=Remove %1? If it is open it will be closed, and any agent that is working will stop.%n%nYour settings and chats stay on this computer.

[Tasks]
Name: desktopicon; Description: "Add a desktop shortcut"
Name: startup; Description: "Start awui when I sign in to Windows"; Flags: unchecked
Name: cli; Description: "Command-line tools only, without the app"; GroupDescription: "Advanced"; Flags: unchecked

[Files]
Source: "{#Files}\awui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Files}\awui-tui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Files}\awui-rune.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: WithApp

[InstallDelete]
; Changing an install to the tools alone takes the app away again.
Type: files; Name: "{app}\awui-rune.exe"; Check: not WithApp
Type: files; Name: "{autoprograms}\awui.lnk"; Check: not WithApp
Type: files; Name: "{autodesktop}\awui.lnk"; Check: not (WithApp and WizardIsTaskSelected('desktopicon'))
Type: files; Name: "{userstartup}\awui.lnk"; Check: not (WithApp and WizardIsTaskSelected('startup'))

[Icons]
; The id is the one the running app gives itself (awui-desktop's native.rs), so its window, its pin and its
; notifications are all this shortcut's.
Name: "{autoprograms}\awui"; Filename: "{app}\awui-rune.exe"; AppUserModelID: "awui.desktop"; Check: WithApp
Name: "{autodesktop}\awui"; Filename: "{app}\awui-rune.exe"; AppUserModelID: "awui.desktop"; Tasks: desktopicon; Check: WithApp
Name: "{userstartup}\awui"; Filename: "{app}\awui-rune.exe"; AppUserModelID: "awui.desktop"; Tasks: startup; Check: WithApp

[Registry]
; The name notifications are shown under, which the app writes as it starts.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\awui.desktop"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\awui-rune.exe"; Flags: nowait skipifsilent; Check: WithApp

[Code]
const Environment = 'Environment';

function WithApp: Boolean;
begin
  Result := not WizardIsTaskSelected('cli');
end;

{ How many programs of this install are open, each ended with what it started when `Stop`. Only this folder's: another
  copy of awui, unpacked somewhere else, is left alone. }
function Running(Stop: Boolean): Integer;
var
  Windows, Found, One: Variant;
  At, Code: Integer;
begin
  Result := 0;
  try
    Windows := CreateOleObject('WbemScripting.SWbemLocator');
    Windows := Windows.ConnectServer('.', 'root\cimv2');
    Found := Windows.ExecQuery('SELECT ProcessId, ExecutablePath FROM Win32_Process WHERE Name LIKE "awui%"');
    for At := 0 to Found.Count - 1 do begin
      One := Found.ItemIndex(At);
      if not VarIsNull(One.ExecutablePath) and (CompareText(ExtractFileDir(One.ExecutablePath), ExpandConstant('{app}')) = 0) then begin
        Result := Result + 1;
        if Stop then Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /t /pid ' + IntToStr(One.ProcessId), '', SW_HIDE, ewWaitUntilTerminated, Code);
      end;
    end;
  except
    Log('Open programs could not be listed: ' + GetExceptionMessage);
  end;
end;

{ Closing its window leaves awui in the tray, where its files are still in use. Windows lets go of them a moment after. }
procedure CloseAwui;
var
  Tries: Integer;
begin
  for Tries := 1 to 20 do begin
    if Running(True) = 0 then Exit;
    Sleep(250);
  end;
end;

{ An update asks once, before anything changes; No goes back to the page. }
function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpSelectTasks) and not WizardSilent and (Running(False) > 0) then
    Result := MsgBox('awui is open. Close it and update it? Any agent that is working will stop.', mbConfirmation, MB_YESNO) = IDYES;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseAwui;
  Result := '';
end;

{ A last page's text at the page's own margin, over the width the wizard's picture of a boxed disc would have taken. }
procedure Widen(Text: TNewStaticText);
begin
  Text.Width := Text.Left + Text.Width - ScaleX(24);
  Text.Left := ScaleX(24);
end;

{ The icon keeps the page's own margin, where the wizard would fill the corner with it. }
procedure InitializeWizard;
var
  Image: TBitmapImage;
  Side: Integer;
begin
  WizardForm.WizardBitmapImage2.Visible := False;
  Widen(WizardForm.FinishedHeadingLabel);
  Widen(WizardForm.FinishedLabel);
  Image := WizardForm.WizardSmallBitmapImage;
  Side := ScaleY(36);
  Image.Anchors := [akTop, akRight];
  Image.SetBounds(WizardForm.MainPanel.Width - Side - ScaleX(16), (WizardForm.MainPanel.Height - Side) div 2, Side, Side);
end;

{ Nothing is asked after this page, so its button says what it does. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

{ The app opening is the end of the installation. Without it there is nothing to see, so the last page says what to run. }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpFinished) and WithApp;
end;

{ `Paths` without `Dir`, whatever its case, and every other entry as it was written. }
function Without(Paths, Dir: String): String;
var
  At: Integer;
  One: String;
begin
  Result := '';
  while Paths <> '' do begin
    At := Pos(';', Paths);
    if At = 0 then At := Length(Paths) + 1;
    One := Copy(Paths, 1, At - 1);
    Delete(Paths, 1, At);
    if (One <> '') and (CompareText(RemoveBackslashUnlessRoot(One), Dir) <> 0) then begin
      if Result <> '' then Result := Result + ';';
      Result := Result + One;
    end;
  end;
end;

{ The commands work in any new terminal: this account's own Path names their folder, once. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Paths: String;
begin
  if CurStep <> ssPostInstall then Exit;
  if not RegQueryStringValue(HKCU, Environment, 'Path', Paths) then Paths := '';
  Paths := Without(Paths, ExpandConstant('{app}'));
  if Paths <> '' then Paths := Paths + ';';
  RegWriteExpandStringValue(HKCU, Environment, 'Path', Paths + ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Paths: String;
begin
  if CurUninstallStep = usUninstall then CloseAwui;
  if (CurUninstallStep = usPostUninstall) and RegQueryStringValue(HKCU, Environment, 'Path', Paths) then
    RegWriteExpandStringValue(HKCU, Environment, 'Path', Without(Paths, ExpandConstant('{app}')));
end;
