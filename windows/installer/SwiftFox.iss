; Inno Setup script for the SwiftFox installer.
; Built by windows\build.ps1, which passes the version:  ISCC.exe /DAppVersion=1.4.0 installer\SwiftFox.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define AppName "SwiftFox"
#define AppExe "swiftfox.exe"

[Setup]
AppId={{A8F3C2E1-9B4D-4F6A-8C71-2E5D9A1B0C44}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=tuancris
AppPublisherURL=https://github.com/tuancris/swiftfox-browser
DefaultDirName={localappdata}\Programs\SwiftFox
DefaultGroupName=SwiftFox
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=SwiftFox-{#AppVersion}-windows-x64-setup
SetupIconFile=..\crates\swiftfox-app\assets\swiftfox.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\{#AppName} (Incognito)"; Filename: "{app}\{#AppExe}"; Parameters: "--incognito"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch SwiftFox"; Flags: nowait postinstall skipifsilent
