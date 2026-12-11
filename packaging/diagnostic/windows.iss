; Diagnostic Studio installer for Windows (Inno Setup 6).
; Built by .github/workflows/diagnostic-studio.yml:
;   ISCC.exe /DVersion=<version> /DRoot=<repository> /DBin=<folder of filmcraft.exe> /DOut=<output folder> windows.iss
; Installs beside an official FilmCraft: its own AppId, folder and Start menu entry.

#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{6C1F2B9E-8D4A-4E1B-9C6E-3A7D2F5B8E41}
AppName=Diagnostic Studio
AppVersion={#Version}
AppVerName=Diagnostic Studio {#Version}
AppPublisher=Diagnostic Production
AppPublisherURL=https://github.com/abdoulhamadywone-dot/filmcraft
AppCopyright=Diagnostic Production. Conception: Abdoulhamady Wone. Based on FilmCraft (MIT OR Apache-2.0).
DefaultDirName={autopf}\Diagnostic Studio
DefaultGroupName=Diagnostic Studio
DisableProgramGroupPage=yes
; per-user install by default (no admin prompt); the dialog offers all users too
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#Out}
OutputBaseFilename=DiagnosticStudio-{#Version}-windows-x64-setup
SetupIconFile={#Root}\assets\app-icon\filmcraft.ico
UninstallDisplayIcon={app}\Diagnostic Studio.exe
UninstallDisplayName=Diagnostic Studio
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; an update closes a running Diagnostic Studio before it replaces the program
CloseApplications=force
RestartApplications=no
LicenseFile={#Root}\LICENSE-MIT

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Bin}\filmcraft.exe"; DestDir: "{app}"; DestName: "Diagnostic Studio.exe"; Flags: ignoreversion
; the command line and MCP server for AI assistants (`diagnostic-studio-cli mcp`)
Source: "{#Bin}\filmcraft-cli.exe"; DestDir: "{app}"; DestName: "diagnostic-studio-cli.exe"; Flags: ignoreversion
Source: "{#Root}\packaging\diagnostic\MCP.md"; DestDir: "{app}"; DestName: "Connecter une IA (MCP).txt"; Flags: ignoreversion
Source: "{#Root}\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion
Source: "{#Root}\LICENSE-MIT"; DestDir: "{app}"; DestName: "LICENSE-MIT.txt"; Flags: ignoreversion
Source: "{#Root}\LICENSE-APACHE"; DestDir: "{app}"; DestName: "LICENSE-APACHE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Diagnostic Studio"; Filename: "{app}\Diagnostic Studio.exe"
Name: "{autodesktop}\Diagnostic Studio"; Filename: "{app}\Diagnostic Studio.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Diagnostic Studio.exe"; Description: "{cm:LaunchProgram,Diagnostic Studio}"; Flags: nowait postinstall skipifsilent
; an update from inside the app runs this installer silently: start the new version when it is done
Filename: "{app}\Diagnostic Studio.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent
