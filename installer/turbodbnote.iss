#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef SourceDir
  #error SourceDir is required
#endif
#ifndef OutputDir
  #error OutputDir is required
#endif
#ifndef IconFile
  #error IconFile is required
#endif

#ifndef AppFlavor
  #define AppFlavor "full"
#endif

[Setup]
AppId={{48E57826-489A-4C7B-A181-FBA086AB71D6}
AppName=TurboDBNote
AppVersion={#AppVersion}
AppVerName=TurboDBNote {#AppVersion}
VersionInfoVersion={#AppVersion}
; Preserve the installation location and running-app identity for upgrades.
DefaultDirName={localappdata}\Programs\TurboDbNote
DefaultGroupName=TurboDBNote
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDir}
#if AppFlavor == "minimal"
OutputBaseFilename=TurboDBNote-v{#AppVersion}-windows-x64-minimal-setup
#else
OutputBaseFilename=TurboDBNote-v{#AppVersion}-windows-x64-setup
#endif
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\turbodbnote.exe
LicenseFile={#SourceDir}\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; Resolve language before the wizard, including updates launched by older helpers.
ShowLanguageDialog=no
UsePreviousLanguage=yes
UsePreviousAppDir=yes
UsePreviousTasks=yes
DisableWelcomePage=no
WizardImageFile=assets/update-wizard.bmp,assets/update-wizard@2x.bmp,assets/update-wizard@3x.bmp
WizardSmallImageFile=assets/update-small.bmp,assets/update-small@2x.bmp,assets/update-small@3x.bmp
WizardImageStretch=yes
CloseApplications=no
RestartApplications=no
AppMutex=TurboDbNote.Running

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimp"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

Name: "autostart"; Description: "{cm:AutoStart}"; Check: AllowInitialAutostart

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "TurboDBNote"; ValueData: """{app}\turbodbnote.exe"""; Tasks: autostart; Flags: uninsdeletevalue; Check: AllowInitialAutostart

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Excludes: "portable.flag"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\TurboDBNote"; Filename: "{app}\turbodbnote.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\TurboDBNote"; Filename: "{app}\turbodbnote.exe"; WorkingDir: "{app}"; Tasks: desktopicon

; No automatic launch and no deletion of user data directories on uninstall.

[CustomMessages]
english.AutoStart=Start TurboDBNote when I sign in
chinesesimp.AutoStart=登录 Windows 时启动 TurboDBNote
english.UpgradeConfirm=Upgrade TurboDBNote to {#AppVersion}? Your installation location and user data will be retained.
chinesesimp.UpgradeConfirm=升级 TurboDBNote 到 {#AppVersion}？将保留安装位置和用户数据。

[Code]
var
  ExistingInstall: Boolean;

function InitializeSetup(): Boolean;
var
  InstallLocation: String;
begin
  ExistingInstall := RegQueryStringValue(HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{48E57826-489A-4C7B-A181-FBA086AB71D6}_is1',
    'InstallLocation', InstallLocation);
  Result := True;
  if ExistingInstall and not WizardSilent and
    (ExpandConstant('{param:TURBODBNUPDATE|0}') <> '1') then
    Result := MsgBox(CustomMessage('UpgradeConfirm'), mbConfirmation, MB_YESNO) = IDYES;
end;

function AllowInitialAutostart(): Boolean;
begin
  Result := not ExistingInstall and (ExpandConstant('{param:TURBODBNUPDATE|0}') <> '1') and
    not RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'TurboDBNote');
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  { Updates retain the explicitly frozen installation directory. }
  Result := ExistingInstall or (ExpandConstant('{param:TURBODBNUPDATE|0}') = '1');
end;

procedure InitializeWizard;
var
  TextLeft, TextRight: Integer;
begin
  { Keep the application logo to the left of all standard page headings. }
  WizardForm.WizardSmallBitmapImage.Left := ScaleX(12);
  TextLeft := WizardForm.WizardSmallBitmapImage.Left +
    WizardForm.WizardSmallBitmapImage.Width + ScaleX(12);
  TextRight := WizardForm.MainPanel.ClientWidth - ScaleX(12);
  WizardForm.PageNameLabel.Left := TextLeft;
  WizardForm.PageNameLabel.Width := TextRight - TextLeft;
  WizardForm.PageDescriptionLabel.Left := TextLeft;
  WizardForm.PageDescriptionLabel.Width := TextRight - TextLeft;
end;
