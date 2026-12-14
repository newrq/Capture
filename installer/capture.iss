; Inno Setup script for Capture. Build it with tools/build-installer.ps1, which stages the
; files into dist\Capture and passes the version: ISCC /DAppVersion=1.0.0 installer\capture.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppNumericVersion
  #define AppNumericVersion "0.0.0"
#endif
#ifndef StageDir
  #define StageDir "..\dist\Capture"
#endif

[Setup]
AppId={{6F0C2B8E-3C1D-4E5A-9B7F-2D4C8A1E5F30}
AppName=Capture
AppVersion={#AppVersion}
AppVerName=Capture {#AppVersion}
AppPublisher=Capture
AppPublisherURL=https://github.com/newrq/Capture
AppSupportURL=https://github.com/newrq/Capture/issues
; Per-user install: no administrator rights, like the app's own data.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Capture
DisableProgramGroupPage=yes
DisableDirPage=auto
UninstallDisplayIcon={app}\capture.exe
UninstallDisplayName=Capture
OutputDir=..\dist
OutputBaseFilename=Capture-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1903: Windows Graphics Capture with borderless capture.
MinVersion=10.0.18362
; Set by the running app (see INSTALLER_MUTEX in crates/app/src/main.rs).
AppMutex=CaptureAppRunning
CloseApplications=yes
LicenseFile={#StageDir}\licenses\LICENSE-Capture.txt
SetupIconFile={#StageDir}\capture.ico
; Windows wants plain numbers here: 1.0.0-rc.1 becomes 1.0.0.
VersionInfoVersion={#AppNumericVersion}

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\capture.exe"; DestDir: "{app}"; Flags: ignoreversion
; FFmpeg under the LGPL: unmodified shared DLLs, replaceable by the user.
Source: "{#StageDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Capture"; Filename: "{app}\capture.exe"
Name: "{autodesktop}\Capture"; Filename: "{app}\capture.exe"; Tasks: desktopicon

[Registry]
; The app writes its own autostart value; the uninstaller removes it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Capture"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\capture.exe"; Description: "{cm:LaunchProgram,Capture}"; Flags: nowait postinstall skipifsilent
