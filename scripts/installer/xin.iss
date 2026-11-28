; Xin — Windows per-user installer (Inno Setup 6.7+)
;
; Build with scripts/build-installer.cjs, which passes:
;   /DAppVersion=0.1.0
;   /DSourceDir=<dir with xin.exe + xin-mcp.exe>
;   /DOutputDir=<output dir>
;   /DIconFile=<xin.ico>
;   /DWizardImage=<welcome.png>
;   /DSmallImage=<wizard-small.png>
;   /DLangFile=<ChineseSimplified.isl>
;   /DWebView2Bootstrapper=<MicrosoftEdgeWebview2Setup.exe>   (optional)
;
; The installer stays per-user on purpose: the in-app updater replaces
; xin.exe / xin-mcp.exe inside the install directory, so that directory
; must stay writable without elevation. Installing to Program Files would
; break updates (see docs/UPDATE.md).

#define AppName "Xin"
#define AppExe "xin.exe"

[Setup]
AppId={{F16FC070-974F-43C8-B564-DF86BF7B94F6}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Xin
AppPublisherURL=https://github.com/MirJiang/xin
AppSupportURL=https://github.com/MirJiang/xin/issues
AppUpdatesURL=https://github.com/MirJiang/xin/releases
DefaultDirName={localappdata}\xin
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename=xin_{#AppVersion}_x64-setup
Compression=lzma2/max
SolidCompression=yes
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
VersionInfoVersion={#AppVersion}.0
VersionInfoCompany={#AppName}
VersionInfoDescription={#AppName} 安装程序
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}
VersionInfoCopyright=MIT
WizardStyle=modern windows11
WizardSizePercent=120
WizardImageFile={#WizardImage}
WizardSmallImageFile={#SmallImage}
DisableWelcomePage=no
DisableReadyPage=yes
DisableStartupPrompt=yes
AllowNoIcons=yes
CloseApplications=yes
RestartApplications=no
UsePreviousAppDir=yes
ShowLanguageDialog=no
ChangesAssociations=no
LanguageDetectionMethod=none

[Languages]
Name: "chinesesimplified"; MessagesFile: "{#LangFile}"

[Messages]
SetupWindowTitle={#AppName} 安装程序

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce

[Files]
; WebView2 bootstrapper 放在最前面：PrepareToInstall 里要用 ExtractTemporaryFile 取出来，
; 固体压缩下放在大文件后面会先解压前面的内容，拖慢启动检查。
#ifdef WebView2Bootstrapper
Source: "{#WebView2Bootstrapper}"; Flags: dontcopy noencryption
#endif
Source: "{#SourceDir}\xin.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\xin-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Comment: "本地优先的笔记与任务"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "启动 {#AppName}"; Flags: nowait postinstall skipifsilent

[InstallDelete]
; 旧版 Tauri/NSIS 安装器留下的卸载程序，避免「应用和功能」里出现两条 Xin
Type: files; Name: "{app}\uninstall.exe"

[UninstallDelete]
; 应用运行期产生的缓存（不是用户数据；配置在 %APPDATA%\xin，笔记在用户自己的资料库）
Type: filesandordirs; Name: "{app}\updates"
Type: filesandordirs; Name: "{app}\mcp"
Type: files; Name: "{app}\xin-mcp.exe.version"
Type: files; Name: "{app}\*.bak"
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\*.tmp"
Type: files; Name: "{app}\uninstall.exe"

[Code]
const
  WebView2Key = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WebView2DownloadURL = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703';

function WebView2Installed: Boolean;
var
  Version: String;
begin
  Result := True;
  if RegQueryStringValue(HKLM32, WebView2Key, 'pv', Version) and (Version <> '') then Exit;
  if RegQueryStringValue(HKLM64, WebView2Key, 'pv', Version) and (Version <> '') then Exit;
  if RegQueryStringValue(HKCU, WebView2Key, 'pv', Version) and (Version <> '') then Exit;
  Result := False;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  ProgressPage: TOutputProgressWizardPage;
  Bootstrapper: String;
begin
  Result := '';
  if WebView2Installed then Exit;

  Bootstrapper := ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe');
  if not FileExists(Bootstrapper) then
  begin
    try
      ExtractTemporaryFile('MicrosoftEdgeWebview2Setup.exe');
    except
      Result := '安装包内没有可用的 WebView2 安装程序。' + #13#10 + #13#10 +
                '请先手动安装 WebView2 再重新运行本安装程序：' + #13#10 + WebView2DownloadURL;
      Exit;
    end;
  end;
  if not FileExists(Bootstrapper) then
  begin
    Result := '未检测到 Microsoft Edge WebView2 运行时。' + #13#10 + #13#10 +
              '请先安装 WebView2 再重新运行本安装程序：' + #13#10 + WebView2DownloadURL;
    Exit;
  end;

  ProgressPage := nil;
  if not WizardSilent then
  begin
    ProgressPage := CreateOutputProgressPage('准备安装', '正在安装 Microsoft Edge WebView2 运行时，可能需要一分钟…');
    ProgressPage.SetProgress(0, 100);
    ProgressPage.Show;
  end;
  try
    Exec(Bootstrapper, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  finally
    if ProgressPage <> nil then
      ProgressPage.Hide;
    DeleteFile(Bootstrapper);
  end;

  if not WebView2Installed then
    Result := 'Microsoft Edge WebView2 运行时安装失败（退出码 ' + IntToStr(ResultCode) + '）。' + #13#10 + #13#10 +
              '请检查网络后重试，或手动安装：' + #13#10 + WebView2DownloadURL;
end;

procedure RemoveLegacyNsisEntry;
var
  Names: TArrayOfString;
  I: Integer;
  BaseKey, DisplayName, UninstallString: String;
begin
  BaseKey := 'Software\Microsoft\Windows\CurrentVersion\Uninstall';
  if not RegGetSubkeyNames(HKCU, BaseKey, Names) then Exit;
  for I := 0 to GetArrayLength(Names) - 1 do
  begin
    if RegQueryStringValue(HKCU, BaseKey + '\' + Names[I], 'DisplayName', DisplayName) and
       (CompareText(DisplayName, 'Xin') = 0) and
       RegQueryStringValue(HKCU, BaseKey + '\' + Names[I], 'UninstallString', UninstallString) and
       (Pos('uninstall.exe', Lowercase(UninstallString)) > 0) then
      RegDeleteKeyIncludingSubkeys(HKCU, BaseKey + '\' + Names[I]);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    RemoveLegacyNsisEntry;
    DeleteFile(ExpandConstant('{app}\uninstall.exe'));
  end;
end;

procedure InitializeWizard;
begin
  WizardForm.WelcomeLabel1.Caption := '欢迎使用 {#AppName} 安装向导';
  WizardForm.WelcomeLabel2.Caption :=
    '这个向导将引导你完成 {#AppName} {#AppVersion} 的安装。' + #13#10 + #13#10 +
    '· 默认安装到当前用户目录，不需要管理员权限' + #13#10 +
    '· 安装主程序、MCP 服务与卸载程序，约 17 MB' + #13#10 +
    '· 覆盖安装会保留现有笔记与数据库';
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  // FinishedLabel 会在页面切换时被 Inno 重置，必须在这里改。
  if CurPageID = wpFinished then
  begin
    WizardForm.FinishedHeadingLabel.Caption := '完成 {#AppName} 安装向导';
    WizardForm.FinishedLabel.Caption :=
      '{#AppName} 已安装到你的电脑。' + #13#10 + #13#10 +
      '点击“完成”退出安装程序。';
  end;
end;
