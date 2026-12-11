; Lumacut installer (Inno Setup 6). Built by packaging\package.ps1, which passes:
;   /DAppVersion=0.1.0 /DStageDir=<staged app folder> /DOutputDir=<dist> /DIconFile=<lumacut.ico>

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef StageDir
  #error StageDir is not defined: run packaging\package.ps1
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

#define AppName "Lumacut"
#define AppExe "lumacut.exe"

[Setup]
AppId={{6F1C2D7A-4B8E-4E1F-9C3A-2D5B7E8F9A10}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Lumacut
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Installs without admin rights (per user) unless the user chooses "all users".
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=Lumacut-{#AppVersion}-win64-setup
#ifdef IconFile
SetupIconFile={#IconFile}
#endif
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "assoc"; Description: "Open Lumacut projects (.lcp) with Lumacut"; GroupDescription: "File associations:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; .lcp project files
Root: HKA; Subkey: "Software\Classes\.lcp"; ValueType: string; ValueName: ""; ValueData: "Lumacut.Project"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\Lumacut.Project"; ValueType: string; ValueName: ""; ValueData: "Lumacut project"; Flags: uninsdeletekey; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\Lumacut.Project\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\Lumacut.Project\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: assoc
; Offer Lumacut in Explorer's "Open with" menu for media files (does not take over defaults).
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".lcp"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mp4"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mov"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mkv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".webm"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".avi"; ValueData: ""

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; Optional: let AI assistants drive Lumacut through its MCP server (off by default).
Filename: "{app}\lumacut-mcp.exe"; Parameters: "setup claude-desktop"; Description: "Connect Lumacut to Claude Desktop (AI video editing)"; Flags: postinstall skipifsilent unchecked runhidden
Filename: "{app}\lumacut-mcp.exe"; Parameters: "setup antigravity"; Description: "Connect Lumacut to Antigravity"; Flags: postinstall skipifsilent unchecked runhidden

[UninstallRun]
; Remove the MCP registrations this copy added (entries pointing elsewhere are kept).
Filename: "{app}\lumacut-mcp.exe"; Parameters: "setup claude-desktop --remove"; Flags: runhidden; RunOnceId: "RemoveMcpClaude"
Filename: "{app}\lumacut-mcp.exe"; Parameters: "setup antigravity --remove"; Flags: runhidden; RunOnceId: "RemoveMcpAgy"
