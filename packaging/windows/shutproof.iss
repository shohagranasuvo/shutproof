; Installs for the current user only, so Windows does not ask for an administrator.
#ifndef Version
  #define Version "0.0.0"
#endif
[Setup]
AppId={{6D1F6C0E-6B0B-4C53-9D0C-2B7B1E8C7A54}
AppName=Shutproof
AppVersion={#Version}
AppPublisher=Shohag Rana
AppPublisherURL=https://github.com/shohagranasuvo/shutproof
DefaultDirName={localappdata}\Programs\Shutproof
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
LicenseFile=..\..\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=Shutproof-{#Version}-windows-x64-setup
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\Shutproof.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=force

[Files]
Source: "..\..\dist\Shutproof.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Shutproof"; Filename: "{app}\Shutproof.exe"

[Registry]
; The app adds this itself; here we only make sure it goes away again.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Shutproof"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\Shutproof.exe"; Description: "Open Shutproof"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Stop it, then put the lid setting back the way it was.
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM Shutproof.exe"; Flags: runhidden; RunOnceId: "stop"
Filename: "{app}\Shutproof.exe"; Parameters: "--restore"; Flags: runhidden; RunOnceId: "restore"

[UninstallDelete]
Type: filesandordirs; Name: "{userappdata}\Shutproof"
