; Rillune for Windows — an Inno Setup 6 script.
;
; Build it with tools/package-windows.ps1, which builds the size-optimised `dist`
; profile, stages the executable in dist\ and passes the version from Cargo.toml,
; so this file never carries a second version number of its own:
;
;   ISCC /DMyAppVersion=0.2.0 packaging\Rillune.iss
;
; The installer is meant to be quick to get through:
; - per user, so there is no administrator prompt;
; - no licence or folder pages: one page with the desktop shortcut tick box, the
;   install, and a finish page that starts Rillune;
; - it follows Windows' light or dark mode.
; Rillune's own data lives under %LOCALAPPDATA%\Rillune-GPUI and is left behind by
; the uninstaller, so reinstalling does not lose a library.

#define MyAppName "Rillune"
#ifndef MyAppVersion
  #define MyAppVersion "0.2.0"
#endif
#define MyAppPublisher "apisalam"
#define MyAppExeName "Rillune.exe"

[Setup]
AppId={{7c1f2a48-9f31-4f1a-b0d8-5c2b1e6a0d93}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
VersionInfoVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} setup
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
; Pages: shortcut choice, progress, finish. A reinstall goes to the same folder.
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
UsePreviousAppDir=yes
CloseApplications=yes
RestartApplications=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=Rillune-Setup-{#MyAppVersion}
SetupIconFile=..\assets\rillune.ico
WizardStyle=modern dynamic
WizardSizePercent=100
WizardSmallImageFile=..\assets\hicolor\64x64\apps\rillune.png
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes

[Messages]
FinishedLabel=Rillune is installed. Your library, settings and sign-ins are kept in your user folder, so they survive updates and reinstalls.

[Tasks]
Name: "desktopicon"; Description: "Put Rillune on the &desktop"

[Files]
Source: "..\dist\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; DestName: "README.txt"; Flags: ignoreversion
Source: "..\assets\fonts\OFL.txt"; DestDir: "{app}\licences"; DestName: "Inter font (OFL).txt"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}\licences"; DestName: "Rillune (MIT).txt"; Flags: ignoreversion
Source: "..\packaging\third-party.txt"; DestDir: "{app}\licences"; DestName: "Open-source notices.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Comment: "Play music, with lyrics and a sound lab"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Comment: "Play music, with lyrics and a sound lab"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Start {#MyAppName}"; Flags: nowait postinstall skipifsilent
; An update from inside Rillune runs this installer with /SILENT /UPDATE=1 after
; closing itself; the new version opens again when it is in place.
Filename: "{app}\{#MyAppExeName}"; Flags: nowait; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

[UninstallDelete]
; The shortcut the installer made, and nothing else. The library stays.
Type: files; Name: "{autodesktop}\{#MyAppName}.lnk"
