; Inno Setup script for Flyleaf (https://jrsoftware.org/isinfo.php, version 6.3+).
; Build the installer with packaging\windows\build-installer.ps1, or by hand:
;   cargo build --release
;   iscc /DAppVersion=0.1.0 packaging\windows\flyleaf.iss
; The result is packaging\windows\out\Flyleaf-<version>-setup.exe

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
; Where the program was built, seen from the top folder.
#ifndef Target
  #define Target "target\release"
#endif
#define AppName "Flyleaf"
#define AppExe "flyleaf.exe"
#define Root "..\.."

[Setup]
; Never change AppId: it is how upgrades find the previous installation.
AppId={{7744EC41-FD6D-4011-9954-323981121317}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\{#AppExe}
SetupIconFile={#Root}\packaging\icons\flyleaf.ico
OutputDir=out
OutputBaseFilename=Flyleaf-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Installs for the current user without administrator rights by default;
; the first page lets the user choose "for all users" instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
; Whatever still uses the program is dealt with in PrepareToInstall below.
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"

[CustomMessages]
english.CloseFlyleaf=Flyleaf is still open. Please close it, then click OK to continue.
german.CloseFlyleaf=Flyleaf ist noch geöffnet. Bitte schließe es und klicke dann auf OK, um fortzufahren.
spanish.CloseFlyleaf=Flyleaf sigue abierto. Ciérralo y haz clic en Aceptar para continuar.
italian.CloseFlyleaf=Flyleaf è ancora aperto. Chiudilo, poi fai clic su OK per continuare.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Root}\{#Target}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Root}\assets\fonts\patrick-hand\OFL.txt"; DestDir: "{app}\licenses"; DestName: "PatrickHand-OFL.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Takes Flyleaf out of Claude's settings again.
Filename: "{app}\{#AppExe}"; Parameters: "disconnect"; Flags: runhidden; RunOnceId: "Disconnect"

[UninstallDelete]
Type: files; Name: "{app}\flyleaf.old-*.exe"

[Code]
{ Claude keeps Flyleaf running in the background while it is connected.
  Windows cannot replace a program that is running, but it can rename it. So
  the old one is moved aside, and the one that Claude runs then starts the new
  one by itself. What was moved aside is deleted by the next update. }
var
  MovedTo: String;

function OldProgram(Number: Integer): String;
begin
  Result := ExpandConstant('{app}\flyleaf.old-') + IntToStr(Number) + '.exe';
end;

{ Runs before Setup looks for programs that are in use. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Number: Integer;
begin
  Result := '';
  if FindWindowByWindowName('{#AppName}') <> 0 then
    if SuppressibleMsgBox(CustomMessage('CloseFlyleaf'), mbInformation, MB_OKCANCEL, IDOK) = IDCANCEL then
    begin
      Result := CustomMessage('CloseFlyleaf');
      Exit;
    end;

  { Those still running cannot be deleted yet and stay. }
  for Number := 1 to 20 do
    DeleteFile(OldProgram(Number));

  if FileExists(ExpandConstant('{app}\{#AppExe}')) then
    for Number := 1 to 20 do
      if not FileExists(OldProgram(Number)) then
      begin
        if RenameFile(ExpandConstant('{app}\{#AppExe}'), OldProgram(Number)) then
          MovedTo := OldProgram(Number);
        Exit;
      end;
end;

procedure DeinitializeSetup();
begin
  { Cancelled or failed before the new program was there: put the old back. }
  if MovedTo <> '' then
    if not FileExists(ExpandConstant('{app}\{#AppExe}')) then
      RenameFile(MovedTo, ExpandConstant('{app}\{#AppExe}'))
    else
      DeleteFile(MovedTo);
end;
