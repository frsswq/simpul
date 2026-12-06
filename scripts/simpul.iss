; Simpul native per-user Windows installer (Inno Setup 6).
;
; Invoked by scripts/package-windows.ps1 with:
;   ISCC.exe /DMyAppVersion=<ver> /DMyAppNumericVersion=<w.x.y.z> /DMyAppArch=<x64>
;            /DMyStageDir=<dir> /DMyOutputDir=<dir> /DMySetupIcon=<ico> scripts\simpul.iss

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif
#ifndef MyAppNumericVersion
  #define MyAppNumericVersion "0.1.0.0"
#endif
#ifndef MyAppArch
  #define MyAppArch "x64"
#endif
#ifndef MyStageDir
  #define MyStageDir "..\target\release-thin"
#endif
#ifndef MyOutputDir
  #define MyOutputDir "..\dist"
#endif
#ifndef MySetupIcon
  #define MySetupIcon "..\apps\desktop\assets\icons\simpul.ico"
#endif

[Setup]
; Stable GUID so newer releases upgrade cleanly in place and appear once in Installed Apps.
AppId={{8F6C4E2B-7B9D-4A31-9A6E-4D1E3F9C2B54}
AppName=Simpul
AppVersion={#MyAppVersion}
AppVerName=Simpul {#MyAppVersion}
AppPublisher=Simpul
VersionInfoVersion={#MyAppNumericVersion}
VersionInfoProductName=Simpul
VersionInfoProductVersion={#MyAppNumericVersion}
VersionInfoDescription=Simpul Swimlane Flowchart Editor Setup
; Per-user install under %LOCALAPPDATA%\Programs\Simpul (zero admin/UAC prompts).
PrivilegesRequired=lowest
DefaultDirName={autopf}\Simpul
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile={#MySetupIcon}
UninstallDisplayIcon={app}\simpul.exe
UninstallDisplayName=Simpul
OutputDir={#MyOutputDir}
OutputBaseFilename=Simpul-{#MyAppVersion}-windows-{#MyAppArch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#MyStageDir}\simpul.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\Inter-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Simpul"; Filename: "{app}\simpul.exe"; Comment: "Simpul Swimlane Flowchart Editor"
Name: "{autodesktop}\Simpul"; Filename: "{app}\simpul.exe"; Comment: "Simpul Swimlane Flowchart Editor"; Tasks: desktopicon

[Registry]
; Per-user ProgId and Open With / Default Apps registration under HKCU\Software\Classes.
Root: HKCU; Subkey: "Software\Classes\Simpul.Flowchart"; ValueType: string; ValueName: ""; ValueData: "Simpul Flowchart"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Simpul.Flowchart\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\simpul.exe,0"
Root: HKCU; Subkey: "Software\Classes\Simpul.Flowchart\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\simpul.exe"" ""%1"""

Root: HKCU; Subkey: "Software\Classes\.vsdx\OpenWithProgids"; ValueType: string; ValueName: "Simpul.Flowchart"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.drawio\OpenWithProgids"; ValueType: string; ValueName: "Simpul.Flowchart"; ValueData: ""; Flags: uninsdeletevalue

Root: HKCU; Subkey: "Software\Classes\Applications\simpul.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Simpul"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\simpul.exe\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\simpul.exe,0"
Root: HKCU; Subkey: "Software\Classes\Applications\simpul.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\simpul.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\Applications\simpul.exe\SupportedTypes"; ValueType: string; ValueName: ".vsdx"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\simpul.exe\SupportedTypes"; ValueType: string; ValueName: ".drawio"; ValueData: ""

[Run]
Filename: "{app}\simpul.exe"; Description: "{cm:LaunchProgram,Simpul}"; Flags: nowait postinstall skipifsilent
