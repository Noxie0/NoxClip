; Rewarp Setup, made with Inno Setup 6.7 (https://jrsoftware.org/isinfo.php):
;   ISCC.exe /DVersion=2.5.6 installer\setup.iss
; Takes the two programs from dist and writes dist\Rewarp-Setup-x64.exe.
;
; Rewarp updates itself with
;   Rewarp-Setup-x64.exe /SILENT /NOCANCEL --dir "<its folder>"
; and up to 2.5.5 with --dir alone. Then there is nothing to choose, and Rewarp
; opens again when it is done.

#ifndef Version
  #error Say which version it is: /DVersion=2.5.6
#endif

[Setup]
AppId=Rewarp
AppName=Rewarp
AppVersion={#Version}
AppVerName=Rewarp {#Version}
AppPublisher=reqonn
AppPublisherURL=https://rewarp.app
AppSupportURL=https://github.com/reqonn/Rewarp/issues
AppUpdatesURL=https://github.com/reqonn/Rewarp/releases
VersionInfoVersion={#Version}
VersionInfoDescription=Rewarp Setup
VersionInfoCopyright=Copyright 2026 reqonn and contributors. Parts by BioBuch. GPL-3.0-only
VersionInfoOriginalFileName=Rewarp-Setup-x64.exe
SourceDir=..
OutputDir=dist
OutputBaseFilename=Rewarp-Setup-x64
Compression=lzma2/max
SolidCompression=yes
SetupLogging=yes

; Only for this user, so Windows never asks for an administrator.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041

DefaultDirName={code:ProgramFolder}
UsePreviousAppDir=no
UsePreviousTasks=no
DirExistsWarning=no
CloseApplications=yes
RestartApplications=no
Uninstallable=not IsPortable
UninstallDisplayName=Rewarp
UninstallDisplayIcon={app}\Rewarp.exe

; The folder, what to add, done. An update only has the page before it starts.
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes

; The colours of the app.
WizardStyle=modern dark hidebevels
WizardBackColor=#0b0b0c
WizardImageFile=
WizardSmallImageFile=assets\icon.png
SetupIconFile=assets\icon.ico

[Messages]
SetupAppTitle=Rewarp Setup
SetupWindowTitle=Rewarp Setup
WizardSelectDir=Install Rewarp
SelectDirDesc=Version {#Version}
SelectDirLabel3=Rewarp will be installed in this folder.
SelectDirBrowseLabel=Click Next to go on, or Browse to choose another folder.
WizardSelectTasks=Install Rewarp
SelectTasksDesc=Version {#Version}
SelectTasksLabel2=Choose what to add, then click Install.
WizardReady=Update Rewarp
ReadyLabel1=Rewarp will be updated to version {#Version}.
ReadyLabel2b=Your clips and settings stay.
WizardPreparing=Rewarp can't be installed yet
PreparingDesc=Version {#Version}
CannotContinue=Then start Setup again.
WizardInstalling=Installing Rewarp
InstallingLabel=This takes a few seconds.
ExitSetupMessage=Rewarp is not installed yet. Exit Setup?
UninstallAppTitle=Rewarp
UninstallAppFullTitle=Remove Rewarp
ConfirmUninstall=Remove Rewarp? Your clips stay on this PC.
WizardUninstalling=Removing Rewarp
UninstallStatusLabel=This takes a few seconds.
StatusUninstalling=Removing Rewarp
UninstalledAll=Rewarp is removed. Your clips are still there.

[Tasks]
Name: desktop; Description: "Desktop shortcut"
Name: startmenu; Description: "Start menu shortcut"
Name: startup; Description: "Start with Windows"

[InstallDelete]
; Left by the Setup of 2.5.5 and before.
Type: files; Name: "{app}\Rewarp-Uninstall.exe"
Type: files; Name: "{app}\rewarp.exe.*.replaced"
Type: files; Name: "{app}\rewarp-recorder.exe.*.replaced"

[Files]
Source: "dist\rewarp.exe"; DestDir: "{app}"; DestName: "Rewarp.exe"; Flags: ignoreversion
Source: "dist\rewarp-recorder.exe"; DestDir: "{app}"; DestName: "Rewarp-Recorder.exe"; Flags: ignoreversion
; The settings from when Rewarp was called Rewind.
Source: "{userappdata}\Rewind\*"; DestDir: "{userappdata}\Rewarp"; Excludes: "\updates,\logs"; Flags: external recursesubdirs createallsubdirs skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall; Check: WasRewind

[Icons]
Name: "{autodesktop}\Rewarp"; Filename: "{app}\Rewarp.exe"; WorkingDir: "{app}"; Check: Wants('desktop', ExpandConstant('{autodesktop}\Rewarp.lnk'))
Name: "{autoprograms}\Rewarp\Rewarp"; Filename: "{app}\Rewarp.exe"; WorkingDir: "{app}"; Check: Wants('startmenu', ExpandConstant('{autoprograms}\Rewarp\Rewarp.lnk'))

[Registry]
; The same entry as the switch in Rewarp's settings makes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "RewarpCaptureDaemon"; ValueData: """{app}\Rewarp-Recorder.exe"""; Check: StartsWithWindows

[Run]
Filename: "{app}\Rewarp-Recorder.exe"; Flags: nowait; Check: CanStart
Filename: "{app}\Rewarp.exe"; Flags: nowait; Check: CanStart and OpensRewarp

[UninstallDelete]
; The icon of the shortcuts up to 2.5.5.
Type: files; Name: "{app}\rewarp.ico"
Type: dirifempty; Name: "{app}"
Type: dirifempty; Name: "{autoprograms}\Rewarp"

[Code]
const
  { The window and the recorder hold these while they run. }
  WindowRuns = 'Local\RewarpUiSingleInstance';
  RecorderRuns = 'Local\RewarpCaptureDaemonSingleton';
  { The entry that starts the recorder with Windows, and the task up to 2.5.1. }
  StartName = 'RewarpCaptureDaemon';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  AppsKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\';
  { Setup starts itself with this to remove that task. }
  RemovesTask = '--remove-task';
  SetupRuns = 'Local\RewarpSetup';

  EVENT_MODIFY_STATE = 2;
  WM_CLOSE = $0010;
  BM_CLICK = $00F5;

var
  { Rewarp was in the folder before. }
  Updates: Boolean;
  { Its settings are still in the folder of Rewind. }
  TakesRewind: Boolean;
  { A task started it with Windows. }
  HadTask: Boolean;
  { When removing: the settings go too. }
  Forgets: Boolean;
  Closing: TOutputMarqueeProgressWizardPage;

function OpenEvent(Access: Cardinal; Inherit: Boolean; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Event: THandle): Boolean;
  external 'SetEvent@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

{ ---- Which Rewarp it is about ---- }

function HasRewarp(Folder: String): Boolean;
begin
  Result := (Folder <> '') and FileExists(AddBackslash(Folder) + 'Rewarp.exe');
end;

{ The folder of the Rewarp that started this Setup, to be updated. }
function AskedFor: String;
var
  I: Integer;
begin
  Result := '';
  for I := 1 to ParamCount - 1 do
    if CompareText(ParamStr(I), '--dir') = 0 then
      Result := RemoveBackslashUnlessRoot(ParamStr(I + 1));
end;

{ Where the list of installed apps says that it is. }
function Registered(Key: String): String;
begin
  Result := '';
  if RegQueryStringValue(HKCU, AppsKey + Key, 'InstallLocation', Result) then
    Result := RemoveBackslashUnlessRoot(Result);
end;

{ Of the Rewarp that is there, or the usual place. }
function ProgramFolder(Param: String): String;
begin
  Result := AskedFor;
  if not HasRewarp(Result) then
    Result := Registered('Rewarp_is1');
  if not DirExists(Result) then
    Result := Registered('Rewarp');
  if not DirExists(Result) then
    Result := ExpandConstant('{autopf}\Rewarp');
end;

{ Keeps its settings in its own folder and leaves nothing in Windows. }
function IsPortable: Boolean;
begin
  Result := FileExists(AddBackslash(WizardDirValue) + 'portable.flag');
end;

{ ---- What it gets ---- }

{ An update does not bring back a shortcut somebody removed. }
function Wants(Task, Shortcut: String): Boolean;
begin
  if IsPortable then
    Result := False
  else if Updates then
    Result := FileExists(Shortcut)
  else
    Result := WizardIsTaskSelected(Task);
end;

function HasTask: Boolean;
begin
  Result := FileExists(ExpandConstant('{sys}\Tasks\') + StartName);
end;

{ An update leaves the entry as it is. One in place of the task it needs. }
function StartsWithWindows: Boolean;
begin
  if IsPortable then
    Result := False
  else if Updates then
    Result := HadTask and not HasTask
  else
    Result := WizardIsTaskSelected('startup');
end;

function WasRewind: Boolean;
begin
  Result := TakesRewind;
end;

function OpensRewarp: Boolean;
begin
  Result := not WizardSilent or (AskedFor <> '');
end;

{ Rewarp must not run as administrator only because Setup does. Where Windows
  never asks for permission, everything does. }
function CanStart: Boolean;
var
  Asks: Cardinal;
begin
  Result := not IsAdmin or
    (RegQueryDWordValue(HKLM, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System', 'EnableLUA', Asks) and (Asks = 0));
end;

{ ---- Closing the Rewarp that runs ---- }

function IsGone(Mutex: String; Seconds: Integer): Boolean;
var
  Left: Integer;
begin
  Left := Seconds * 10;
  while CheckForMutexes(Mutex) and (Left > 0) do begin
    if Closing <> nil then
      Closing.Animate;
    Sleep(100);
    Left := Left - 1;
  end;
  Result := not CheckForMutexes(Mutex);
end;

{ Asks both to close. The recorder saves what it works on first, for two
  minutes at most. The window goes before it, as it would start a new one. }
function CloseRewarp: Boolean;
var
  Quit: THandle;
  Recorder: HWND;
begin
  Quit := OpenEvent(EVENT_MODIFY_STATE, False, 'Local\RewarpUiQuit');
  if Quit <> 0 then begin
    SetEvent(Quit);
    CloseHandle(Quit);
  end;
  Result := IsGone(WindowRuns, 10);
  if Result then begin
    Recorder := FindWindowByClassName('RewarpTrayHostWnd');
    { Refused if the recorder runs as administrator and Setup does not. }
    if (Recorder <> 0) and PostMessage(Recorder, WM_CLOSE, 0, 0) then
      IsGone(RecorderRuns, 120);
    Result := IsGone(RecorderRuns, 2);
  end;
end;

{ Up to 2.5.1 a task started Rewarp as administrator. Only an administrator can
  close that one and remove the task. }
procedure RemoveTask;
var
  Tasks: Variant;
begin
  CloseRewarp;
  try
    Tasks := CreateOleObject('Schedule.Service');
    Tasks.Connect();
    Tasks.GetFolder('\').DeleteTask(StartName, 0);
  except
    Log('The task stays: ' + GetExceptionMessage);
  end;
end;

{ So Setup starts once more for that, and Windows asks for permission. }
procedure RemoveTaskAsAdmin;
var
  Code: Integer;
begin
  if IsAdmin then
    RemoveTask
  else begin
    SuppressibleMsgBox('Your version of Rewarp starts through a Windows task. The new one does not need it.' + #13#10#13#10 +
      'Windows will now ask for permission to remove the task.', mbInformation, MB_OK, IDOK);
    ShellExec('runas', ExpandConstant('{srcexe}'), RemovesTask, '', SW_SHOW, ewWaitUntilTerminated, Code);
  end;
end;

{ Up to 2.0.3 Rewarp was called Rewind. BioBuch's Rewind has the same names but
  another publisher. Its uninstaller closes it and keeps the settings. }
procedure RemoveRewind;
var
  Publisher: String;
  Code: Integer;
begin
  if RegQueryStringValue(HKCU, AppsKey + 'Rewind', 'Publisher', Publisher) and (Publisher = 'reqonn') then begin
    Exec(Registered('Rewind') + '\Rewind-Uninstall.exe', '--uninstall --quiet', '', SW_SHOW, ewWaitUntilTerminated, Code);
    TakesRewind := not DirExists(ExpandConstant('{userappdata}\Rewarp'));
  end;
end;

{ ---- Setup ---- }

function InitializeSetup: Boolean;
begin
  Result := False;
  if ParamStr(1) = RemovesTask then
    RemoveTask
  else if CheckForMutexes(SetupRuns) then
    SuppressibleMsgBox('Rewarp Setup is already open.', mbInformation, MB_OK, IDOK)
  else if not FileExists(ExpandConstant('{sys}\mfplat.dll')) or not FileExists(ExpandConstant('{sys}\mfreadwrite.dll')) then
    SuppressibleMsgBox('Windows media features are missing on this PC.' + #13#10#13#10 +
      'Add the Media Feature Pack in the Windows settings under Optional features, then start Setup again.',
      mbError, MB_OK, IDOK)
  else begin
    CreateMutex(SetupRuns);
    Result := True;
  end;
end;

procedure InitializeWizard;
begin
  Closing := CreateOutputMarqueeProgressPage('Installing Rewarp', 'Version {#Version}');
  Closing.SetText('Closing Rewarp', '');
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := ((PageID = wpSelectDir) or (PageID = wpSelectTasks)) and
    ((AskedFor <> '') or HasRewarp(WizardDirValue));
end;

{ Without a list the page only has its one line. }
function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := '';
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
  if CurPageID = wpReady then begin
    WizardForm.NextButton.Caption := 'Update';
    { Rewarp asked for it, so nobody has to click. }
    if AskedFor <> '' then
      PostMessage(WizardForm.NextButton.Handle, BM_CLICK, 0, 0);
  end;
end;

{ Whether files can be made in the folder, or in the one it will be in. }
function CanWrite(Folder: String): Boolean;
var
  Probe: String;
begin
  while not DirExists(Folder) and (ExtractFileDir(Folder) <> Folder) do
    Folder := ExtractFileDir(Folder);
  Probe := AddBackslash(Folder) + 'rewarp-setup.tmp';
  Result := SaveStringToFile(Probe, '', False);
  DeleteFile(Probe);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Closed: Boolean;
begin
  Result := '';
  Updates := HasRewarp(WizardDirValue);
  if not CanWrite(WizardDirValue) then
    Result := 'Only an administrator can change this folder. Choose another one, or right-click Setup and choose "Run as administrator".'
  else if FindWindowByWindowName('Rewarp Photo') <> 0 then
    Result := 'The screenshot editor is open. Close it first.'
  else begin
    Closing.Show;
    try
      HadTask := HasTask and not IsPortable;
      if HadTask then
        RemoveTaskAsAdmin;
      Closed := CloseRewarp;
      if not Closed then
        Result := 'Rewarp is still running. Right-click its icon in the taskbar and choose Quit Rewarp first.'
      else
        RemoveRewind;
    finally
      Closing.Hide;
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  { The entry of the Setup before this one, which is gone now. }
  if (CurStep = ssPostInstall) and (CompareText(Registered('Rewarp'), ExpandConstant('{app}')) = 0) then
    RegDeleteKeyIncludingSubkeys(HKCU, AppsKey + 'Rewarp');
  if (CurStep = ssDone) and OpensRewarp and not CanStart then
    SuppressibleMsgBox('Rewarp is installed. You can open it now.', mbInformation, MB_OK, IDOK);
end;

{ ---- Removing Rewarp ---- }

function IsOurs(Command: String): Boolean;
begin
  Result := Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0;
end;

{ What Rewarp itself put into Windows, if it was the one in this folder. }
procedure ForgetInWindows;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, RunKey, StartName, Command) and IsOurs(Command) then
    RegDeleteValue(HKCU, RunKey, StartName);
  if RegQueryStringValue(HKCU, 'Software\Classes\Rewarp.Screenshot\shell\open\command', '', Command) and IsOurs(Command) then begin
    RegDeleteValue(HKCU, 'Software\RegisteredApplications', 'Rewarp');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Rewarp');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\Rewarp.Screenshot');
  end;
end;

{ Only what Rewarp made. Clips somebody keeps in there stay. }
procedure ForgetSettings;
var
  Data: String;
  Names: TArrayOfString;
  I: Integer;
begin
  Data := ExpandConstant('{userappdata}\Rewarp\');
  Names := StringSplit('edits|exports|game_icons|logs|replay|small|sounds|text|updates', ['|'], stExcludeEmpty);
  for I := 0 to GetArrayLength(Names) - 1 do
    DelTree(Data + Names[I], True, True, True);
  Names := StringSplit('settings.*|config.*|clips.db*|screenshots.json|snip.json|seen_version|report_id|show_screenshots|recording-folders.txt|.fullscreen_active', ['|'], stExcludeEmpty);
  for I := 0 to GetArrayLength(Names) - 1 do
    DelTree(Data + Names[I], False, True, False);
  RemoveDir(Data);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then begin
    if not CloseRewarp then begin
      SuppressibleMsgBox('Rewarp is still running. Right-click its icon in the taskbar and choose Quit Rewarp first.', mbError, MB_OK, IDOK);
      Abort;
    end;
    Forgets := not UninstallSilent and (MsgBox('Keep your settings for the next time?', mbConfirmation, MB_YESNO) = IDNO);
    ForgetInWindows;
  end;
  if (CurUninstallStep = usPostUninstall) and Forgets then
    ForgetSettings;
end;
