; Inno Setup script. Build: ISCC /DAppVersion=0.1.26 installer\stowaway.iss
#ifndef AppVersion
  #define AppVersion "0.1.26"
#endif

[Setup]
AppId={{6E1C1B52-7A3F-4C5B-9D1E-5F0B2C7A9E41}
AppName=Launched
AppVersion={#AppVersion}
AppPublisher=404twillCODE
AppPublisherURL=https://github.com/404twillCODE/Launched
DefaultDirName={autopf}\Launched
DefaultGroupName=Launched
DisableProgramGroupPage=yes
OutputDir=Output
OutputBaseFilename=Launched-{#AppVersion}-setup-x64
SetupIconFile=..\assets\stowaway.ico
UninstallDisplayIcon={app}\launched.exe
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
WizardStyle=modern
LicenseFile=..\LICENSE

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start Launched with Windows"; Flags: unchecked

[Files]
Source: "..\target\release\launched.exe"; DestDir: "{app}"; Flags: ignoreversion
; Keep existing pinned/game shortcuts working when upgrading an old installation.
Source: "..\target\release\launched.exe"; DestDir: "{app}"; DestName: "stowaway.exe"; Flags: ignoreversion; Check: FileExists(ExpandConstant('{app}\stowaway.exe'))
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Launched"; Filename: "{app}\launched.exe"
Name: "{autodesktop}\Launched"; Filename: "{app}\launched.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Stowaway"; Flags: deletevalue; Tasks: startup
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Launched"; ValueData: """{app}\launched.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\launched.exe"; Description: "Launch Launched"; Flags: nowait postinstall skipifsilent

; User data (library database, artwork) lives in %APPDATA%\Stowaway and is deliberately left in place on uninstall.
