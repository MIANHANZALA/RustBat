[Setup]
AppId={{9F2B4E1A-6C8D-4B3A-A1E7-5D2C9F0B8E41}
AppName=RustBat
AppVersion=1.0.0-rc.2
DefaultDirName={autopf}\RustBat
DefaultGroupName=RustBat
PrivilegesRequired=lowest
CloseApplications=yes
OutputDir=..\dist
OutputBaseFilename=RustBat-Setup
SetupIconFile=..\assets\branding\RustBat-Infinity.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "..\dist\RustBat.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\RustBat"; Filename: "{app}\RustBat.exe"; IconFilename: "{app}\RustBat.exe"
Name: "{autodesktop}\RustBat"; Filename: "{app}\RustBat.exe"; IconFilename: "{app}\RustBat.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked
