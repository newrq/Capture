; Inno Setup script for Kuroclip. Build it with tools/build-installer.ps1, which stages the
; files into dist\Kuroclip and passes the version: ISCC /DAppVersion=1.0.0 installer\kuroclip.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppNumericVersion
  #define AppNumericVersion "0.0.0"
#endif
#ifndef StageDir
  #define StageDir "..\dist\Kuroclip"
#endif

[Setup]
AppId={{6F0C2B8E-3C1D-4E5A-9B7F-2D4C8A1E5F30}
AppName=Kuroclip
AppVersion={#AppVersion}
AppVerName=Kuroclip {#AppVersion}
AppPublisher=Kuroclip
AppPublisherURL=https://github.com/newrq/Kuroclip
AppSupportURL=https://github.com/newrq/Kuroclip/issues
; Per-user install: no administrator rights, like the app's own data.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Kuroclip
DisableProgramGroupPage=yes
DisableDirPage=auto
UninstallDisplayIcon={app}\kuroclip.exe
UninstallDisplayName=Kuroclip
OutputDir=..\dist
OutputBaseFilename=Kuroclip-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1903: Windows Graphics Capture with borderless capture.
MinVersion=10.0.18362
; Set by the running app (see INSTALLER_MUTEX in crates/app/src/main.rs); CaptureAppRunning
; is the name versions before the rename to Kuroclip used.
AppMutex=KuroclipAppRunning,CaptureAppRunning
CloseApplications=yes
LicenseFile={#StageDir}\licenses\LICENSE-Kuroclip.txt
SetupIconFile={#StageDir}\kuroclip.ico
; Windows wants plain numbers here: 1.0.0-rc.1 becomes 1.0.0.
VersionInfoVersion={#AppNumericVersion}

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\kuroclip.exe"; DestDir: "{app}"; Flags: ignoreversion
; FFmpeg under the LGPL: unmodified shared DLLs, replaceable by the user.
Source: "{#StageDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs

[InstallDelete]
; Left by versions from before the rename to Kuroclip.
Type: files; Name: "{app}\capture.exe"
Type: files; Name: "{autoprograms}\Capture.lnk"
Type: files; Name: "{autodesktop}\Capture.lnk"

[Icons]
Name: "{autoprograms}\Kuroclip"; Filename: "{app}\kuroclip.exe"
Name: "{autodesktop}\Kuroclip"; Filename: "{app}\kuroclip.exe"; Tasks: desktopicon

[Registry]
; The app writes its own autostart value; the uninstaller removes it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Kuroclip"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\kuroclip.exe"; Description: "{cm:LaunchProgram,Kuroclip}"; Flags: nowait postinstall skipifsilent

[Code]
function InitializeSetup(): Boolean;
var
  Attempt: Integer;
begin
  Result := True;
  if ExpandConstant('{param:KUROUPDATE|0}') = '1' then
    for Attempt := 1 to 150 do
    begin
      if not CheckForMutexes('KuroclipAppRunning') then
        Exit;
      Sleep(100);
    end;
end;
