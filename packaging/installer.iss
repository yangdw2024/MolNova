; Inno Setup Script for MolNova v4.2 (P8-03 Per-User Non-Admin Installer Specification)
#define MyAppName "MolNova"
#define MyAppVersion "4.2.1"
#define MyAppPublisher "MolNova Scientific"
#define MyAppExeName "molnova.exe"

[Setup]
AppId={{9B78D8D3-E623-4889-BAE8-3199B9A6DE01}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
; Per-user installation by default (no Administrator elevation required)
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
SetupIconFile=..\assets\app_icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
OutputDir=..\dist
OutputBaseFilename=MolNova-{#MyAppVersion}-windows-x64-Setup
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
; Preserve existing user configuration and .mproj files across upgrades
UsePreviousAppDir=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; Program binaries and resources only; user .mproj and %APPDATA%\MolNova are NEVER overwritten or deleted
Source: "..\target\release\molnova.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\packaging\molnova.exe.manifest"; DestDir: "{app}"; DestName: "molnova.exe.manifest"; Flags: ignoreversion
Source: "..\assets\app_icon.ico"; DestDir: "{app}\resources"; Flags: ignoreversion
Source: "..\assets\i18n\*.json"; DestDir: "{app}\resources\i18n"; Flags: ignoreversion
Source: "..\dist\portable\MolNova-portable\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\portable\MolNova-portable\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\resources\app_icon.ico"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{userdesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\resources\app_icon.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
