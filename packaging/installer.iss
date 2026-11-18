; Inno Setup Script for MolNova
#define MyAppName "MolNova"
#define MyAppVersion "4.0.0"
#define MyAppPublisher "MolNova Scientific"
#define MyAppExeName "molnova.exe"

[Setup]
AppId={{9B78D8D3-E623-4889-BAE8-3199B9A6DE01}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
OutputDir=..\dist
OutputBaseFilename=MolNova-{#MyAppVersion}-windows-x64-Setup
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\molnova.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\mnbench.exe"; DestDir: "{app}"; Flags: ignoreversion optional

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
