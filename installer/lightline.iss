; LightLine's Windows installer (Inno Setup 6). The release workflow builds it;
; to build it locally (from the repository root):
;
;   iscc /DAppVersion=0.17.0 /DArch=x64 /DSourceExe=target\release\lightline.exe installer\lightline.iss
;
; Arch is x64 or arm64. The setup lands in dist\ as lightline-setup.exe (x64)
; or lightline-setup-arm64.exe. Installs per user by default (no admin rights);
; uninstalling never touches %APPDATA%\LightLine (settings, history, chats).

#ifndef AppVersion
  #error Pass /DAppVersion=X.Y.Z
#endif
; VersionInfoVersion takes numbers only, so a pre-release such as
; 0.18.0-rc.1 is stamped 0.18.0 there (AppVersion keeps the full name).
#if Pos("-", AppVersion) > 0
  #define NumericVersion Copy(AppVersion, 1, Pos("-", AppVersion) - 1)
#else
  #define NumericVersion AppVersion
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\lightline.exe"
#endif
#if Arch == "arm64"
  #define SetupName "lightline-setup-arm64"
  #define Archs "arm64"
#else
  #define SetupName "lightline-setup"
  #define Archs "x64compatible"
#endif

[Setup]
; Never change AppId: it is how upgrades and the uninstaller find the install.
AppId={{E72082D0-9577-47C8-A5EF-A602ECA92C33}
AppName=LightLine
AppVersion={#AppVersion}
AppVerName=LightLine {#AppVersion}
AppPublisher=Mehmood-Ul-Haq
AppPublisherURL=https://github.com/mehmoodulhaq570/LightLine
AppSupportURL=https://github.com/mehmoodulhaq570/LightLine/issues
AppUpdatesURL=https://github.com/mehmoodulhaq570/LightLine/releases
AppCopyright=Copyright (c) 2026 Mehmood-Ul-Haq
VersionInfoVersion={#NumericVersion}
; Per user, in %LOCALAPPDATA%\Programs\LightLine; the first page offers
; "for all users" (Program Files, needs admin) as well.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\LightLine
DefaultGroupName=LightLine
DisableProgramGroupPage=auto
AllowNoIcons=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\lightline.ico
UninstallDisplayIcon={app}\lightline.exe
UninstallDisplayName=LightLine
WizardStyle=modern
DisableWelcomePage=no
WizardImageFile=wizard-large.png,wizard-large-150.png,wizard-large-200.png
WizardSmallImageFile=wizard-small.png,wizard-small-150.png,wizard-small-200.png
ArchitecturesAllowed={#Archs}
ArchitecturesInstallIn64BitMode={#Archs}
MinVersion=10.0
; A running LightLine is asked to close before its files are replaced.
CloseApplications=yes
RestartApplications=no
ChangesEnvironment=yes
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename={#SetupName}

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop icon"; GroupDescription: "Additional icons:"; Flags: unchecked
Name: "contextmenu"; Description: "Add ""Open with &LightLine"" to the right-click menu of files and folders"; GroupDescription: "Other:"
Name: "addtopath"; Description: "Add LightLine to &PATH (start it with ""lightline"" in a terminal)"; GroupDescription: "Other:"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "lightline.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\LightLine"; Filename: "{app}\lightline.exe"
Name: "{autodesktop}\LightLine"; Filename: "{app}\lightline.exe"; Tasks: desktopicon

[Registry]
; HKA is HKCU for a per-user install and HKLM for all users.
Root: HKA; Subkey: "Software\Classes\*\shell\LightLine"; ValueType: string; ValueName: ""; ValueData: "Open with LightLine"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\*\shell\LightLine"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\lightline.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\*\shell\LightLine\command"; ValueType: string; ValueName: ""; ValueData: """{app}\lightline.exe"" ""%1"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\LightLine"; ValueType: string; ValueName: ""; ValueData: "Open with LightLine"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\shell\LightLine"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\lightline.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\LightLine\command"; ValueType: string; ValueName: ""; ValueData: """{app}\lightline.exe"" ""%1"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\LightLine"; ValueType: string; ValueName: ""; ValueData: "Open with LightLine"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\LightLine"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\lightline.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\LightLine\command"; ValueType: string; ValueName: ""; ValueData: """{app}\lightline.exe"" ""%V"""; Tasks: contextmenu

[Run]
Filename: "{app}\lightline.exe"; Description: "Launch LightLine"; Flags: nowait postinstall skipifsilent

[Code]
// PATH: the user's Path for a per-user install, the system Path for all users.
function PathRoot: Integer;
begin
  if IsAdminInstallMode then Result := HKEY_LOCAL_MACHINE else Result := HKEY_CURRENT_USER;
end;

function PathKey: String;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

function PathHas(Paths, Dir: String): Boolean;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';') > 0;
end;

procedure AddToPath(Dir: String);
var
  Paths: String;
begin
  if not RegQueryStringValue(PathRoot, PathKey, 'Path', Paths) then Paths := '';
  if PathHas(Paths, Dir) then Exit;
  if (Paths <> '') and (Copy(Paths, Length(Paths), 1) <> ';') then Paths := Paths + ';';
  RegWriteExpandStringValue(PathRoot, PathKey, 'Path', Paths + Dir);
end;

procedure RemoveFromPath(Dir: String);
var
  Paths: String;
  P: Integer;
begin
  if not RegQueryStringValue(PathRoot, PathKey, 'Path', Paths) then Exit;
  Paths := ';' + Paths + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Paths));
  if P = 0 then Exit;
  Delete(Paths, P, Length(Dir) + 1);
  Paths := Copy(Paths, 2, Length(Paths) - 2);
  RegWriteExpandStringValue(PathRoot, PathKey, 'Path', Paths);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
