; Inno Setup 6 installer script for Folio
#ifndef MyAppVersion
  #define MyAppVersion "0.0.1"
#endif
#ifndef MyAppTag
  #define MyAppTag "v" + MyAppVersion
#endif

#define MyAppName "Folio"
#define MyAppPublisher "Satwik Panda"
#define MyAppURL "https://github.com/SatwikPanda/folio"
#define MyAppIssuesURL "https://github.com/SatwikPanda/folio/issues"
#define MyAppExeName "prism-local.exe"

[Setup]
AppId={{9E5C8A2B-7B4D-4F1E-A8C3-2D1F6E9A4B7C}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppIssuesURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\Folio
DefaultGroupName=Folio
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\prism_logo.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
OutputDir=..\dist
OutputBaseFilename=prism-local-{#MyAppTag}-windows-x86_64-setup
VersionInfoVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\changelog\changelog.md"; DestDir: "{app}\changelog"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\assets\videos\*.mp4"; DestDir: "{app}\assets\videos"; Flags: ignoreversion nocompression
Source: "..\runtime\eloquent\*"; DestDir: "{app}\eloquent"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
