; Inno Setup script for Launched 2. Build with package.ps1, or:
;   ISCC /DAppVersion=1.9.0 installer\launched.iss
;
; The AppId, install folder, executable name and startup entry are the same as the
; Launched 1 installer, so this setup upgrades an existing Launched 1 install in place.
; Never change them.
#ifndef AppVersion
  #define AppVersion "2.0.5"
#endif
#ifndef AppExe
  #define AppExe "..\target\release\launched.exe"
#endif
; Microsoft's Evergreen WebView2 bootstrapper, downloaded beside this script by the
; release workflow. Without it, setup still runs and explains how to get the runtime.
#define WebView2Setup "MicrosoftEdgeWebview2Setup.exe"
#define HaveWebView2Setup FileExists(AddBackslash(SourcePath) + WebView2Setup)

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
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\launched.exe
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
WizardStyle=modern
LicenseFile=..\..\LICENSE
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start Launched with Windows"; Flags: unchecked

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "launched.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
#if HaveWebView2Setup
Source: "{#WebView2Setup}"; DestDir: "{tmp}"; Flags: deleteafterinstall; Check: NeedsWebView2
#endif

[Icons]
Name: "{group}\Launched"; Filename: "{app}\launched.exe"
Name: "{autodesktop}\Launched"; Filename: "{app}\launched.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Stowaway"; Flags: deletevalue; Tasks: startup
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Launched"; ValueData: """{app}\launched.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: startup

[Run]
#if HaveWebView2Setup
Filename: "{tmp}\{#WebView2Setup}"; Parameters: "/silent /install"; StatusMsg: "Installing the Microsoft Edge WebView2 Runtime..."; Flags: waituntilterminated; Check: NeedsWebView2
#endif
Filename: "{app}\launched.exe"; Description: "Launch Launched"; Flags: nowait postinstall skipifsilent; Check: not NeedsWebView2

; User data (the Launched 1 library in %APPDATA%\Launched and the Launched 2 data in
; %LOCALAPPDATA%\Launched\v2) is deliberately left in place on uninstall.

[Code]
const
  WebView2Key = 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WebView2Download = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703';

function HasVersion(Root: Integer; Key: String): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Root, Key, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
end;

{ The registrations Microsoft documents: per-machine (32-bit view on 64-bit Windows) and per-user. }
function NeedsWebView2: Boolean;
begin
  Result := not (HasVersion(HKLM32, WebView2Key) or HasVersion(HKLM64, WebView2Key) or HasVersion(HKCU, WebView2Key));
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ErrorCode: Integer;
begin
  if (CurStep = ssDone) and NeedsWebView2 then
  begin
    if SuppressibleMsgBox('Launched needs the Microsoft Edge WebView2 Runtime, which could not be installed.' + #13#10#13#10 +
      'Select OK to download it from Microsoft. Run the file you get, then open Launched.',
      mbError, MB_OKCANCEL, IDCANCEL) = IDOK then
      ShellExec('open', WebView2Download, '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
  end;
end;
