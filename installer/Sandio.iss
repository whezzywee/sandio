#define Stage "..\target\Sandio-0.12"

[Setup]
AppId=Sandio.Desktop
AppName=Sandio
AppVersion={#AppVersionNumber}
AppPublisher=Sandio
VersionInfoVersion={#AppVersionNumber}.0
VersionInfoDescription=Sandio Setup
DefaultDirName={localappdata}\Programs\Sandio
DefaultGroupName=Sandio
PrivilegesRequired=lowest
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\Sandio.exe
UninstallDisplayName=Sandio
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
RestartApplications=no
UsePreviousTasks=yes
SetupIconFile=..\assets\sandio.ico
WizardStyle=modern dark
WizardImageFile=lake.png
WizardSmallImageFile=mark.png
WizardImageStretch=yes
OutputDir=..\dist
OutputBaseFilename=Sandio-Setup-{#AppVersionNumber}-x64
Compression=lzma2/max
SolidCompression=yes
SetupLogging=no

[Messages]
WizardSelectTasks=Install Sandio
SelectTasksDesc=Chat, talk and share on your local network or over the internet.
SelectTasksLabel2=Sandio will be available from the Start menu for your Windows account. No account is needed.
FinishedHeadingLabel=Sandio is ready
FinishedLabel=Close any older copy of Sandio before opening this one.%n%nAlready have a room? Your rooms stay saved. Update everyone, then choose Upgrade room on one PC. Known PCs join it automatically.

[Tasks]
Name: "desktopicon"; Description: "Add a desktop shortcut"

[Files]
Source: "{#Stage}\Sandio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Sandio-Peer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Sandio.release"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\vcruntime140.dll"; DestDir: "{app}"
Source: "{#Stage}\vcruntime140_1.dll"; DestDir: "{app}"
Source: "{#Stage}\Retro.html"; DestDir: "{app}"; Flags: onlyifdoesntexist
Source: "{#Stage}\START HERE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\THIRD-PARTY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\GPUI-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\DEPENDENCIES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\source\*"; DestDir: "{app}\source"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{userprograms}\Sandio"; Filename: "{app}\Sandio.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Sandio"; Filename: "{app}\Sandio.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\Sandio.exe"; WorkingDir: "{app}"; Description: "Open Sandio"; Flags: nowait postinstall skipifsilent
