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
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"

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
