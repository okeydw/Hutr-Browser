[Setup]
AppId=HutrBrowser
AppName=Hutr Browser
AppVersion={#ReleaseVersion}
DefaultDirName={localappdata}\Programs\Hutr Browser
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
SetupIconFile={#SetupIcon}
UninstallDisplayIcon={app}\hutr-browser.exe
OutputDir={#PackageOutput}
OutputBaseFilename=hutr-browser-windows-x86_64
Compression=lzma2/fast
SolidCompression=yes
RestartApplications=no
WizardStyle=modern

[Files]
Source: "{#RuntimeDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\Hutr Browser"; Filename: "{app}\hutr-browser.exe"

[Run]
Filename: "{app}\hutr-browser.exe"; Description: "Launch Hutr Browser"; Flags: nowait postinstall skipifsilent
