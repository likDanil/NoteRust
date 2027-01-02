#ifndef AppVersion
  #error AppVersion must be supplied by CI
#endif

[Setup]
AppId=likDanil.NoteRust
AppName=NoteRust
AppVersion={#AppVersion}
AppPublisher=likDanil
AppPublisherURL=https://github.com/likDanil/NoteRust
AppUpdatesURL=https://github.com/likDanil/NoteRust/releases
VersionInfoVersion={#AppVersion}.0
VersionInfoDescription=NoteRust Setup
DefaultDirName={localappdata}\Programs\NoteRust
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DisableProgramGroupPage=yes
DisableWelcomePage=no
ShowLanguageDialog=no
UsePreviousTasks=yes
ChangesAssociations=yes
SetupIconFile=..\assets\noterust.ico
UninstallDisplayIcon={app}\noterust.exe
LicenseFile=..\LICENSE
WizardStyle=modern dynamic
WizardSmallImageFile=..\assets\noterust.png
WizardSmallImageFileDynamicDark=..\assets\noterust.png
AppMutex=Local\NoteRust.824B96DB
SetupMutex=NoteRustSetup
CloseApplications=no
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=NoteRust-Setup-x64
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\noterust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\assets\LICENSE-LUCIDE"; DestDir: "{app}"; DestName: "LICENSE-LUCIDE.txt"; Flags: ignoreversion

[Registry]
Root: HKCU; Subkey: "Software\Classes\.noterust"; ValueType: string; ValueData: "NoteRust.Document"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\.noterust\ShellNew"; ValueType: string; ValueName: "NullFile"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\NoteRust.Document"; ValueType: string; ValueData: "Документ NoteRust"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\NoteRust.Document\DefaultIcon"; ValueType: string; ValueData: """{app}\noterust.exe"",0"
Root: HKCU; Subkey: "Software\Classes\NoteRust.Document\shell\open\command"; ValueType: string; ValueData: """{app}\noterust.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\Applications\noterust.exe\SupportedTypes"; ValueType: string; ValueName: ".noterust"; ValueData: ""
; Keep the shared Windows command after uninstall. It has no dependency on NoteRust.
Root: HKCU; Subkey: "Software\Classes\.txt\ShellNew"; ValueType: string; ValueName: "NullFile"; ValueData: ""; Check: NeedsTextDocument
Root: HKCU; Subkey: "Software\Classes\Applications\noterust.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\noterust.exe\SupportedTypes"; ValueType: string; ValueName: ".txt"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\noterust.exe\shell\open\command"; ValueType: string; ValueData: """{app}\noterust.exe"" ""%1"""

[Icons]
Name: "{autoprograms}\NoteRust"; Filename: "{app}\noterust.exe"; AppUserModelID: "likDanil.NoteRust"
Name: "{autodesktop}\NoteRust"; Filename: "{app}\noterust.exe"; Tasks: desktopicon; AppUserModelID: "likDanil.NoteRust"

[Run]
Filename: "{app}\noterust.exe"; Description: "{cm:LaunchProgram,NoteRust}"; Flags: nowait postinstall skipifsilent

[Code]
const
  TextDocumentKey = '.txt\ShellNew';

function NeedsTextDocument: Boolean;
begin
  Result := not (RegValueExists(HKCR, TextDocumentKey, 'NullFile') or
                 RegValueExists(HKCR, TextDocumentKey, 'FileName') or
                 RegValueExists(HKCR, TextDocumentKey, 'Data') or
                 RegValueExists(HKCR, TextDocumentKey, 'Command'));
end;
