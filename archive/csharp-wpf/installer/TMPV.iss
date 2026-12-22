; TMPV Windows installer (Inno Setup 6), per-arch: win-x64 / win-x86(32-bit) / win-arm64
; Built by TMPV.csproj after Publish: ISCC /DPublishDir=<publish> /DOutputDir=<out> /DRid=<rid> /DArchAllowed=<arch> [/DArchMode=<mode>] /DDotNetArch=<arch> TMPV.iss
#ifndef PublishDir
  #define PublishDir "..\publish"
#endif
#ifndef OutputDir
  #define OutputDir "..\publish"
#endif
#ifndef Rid
  #define Rid "win-x64"
#endif
#ifndef ArchAllowed
  #define ArchAllowed "x64compatible"
#endif
#ifndef DotNetArch
  #define DotNetArch "x64"
#endif

#define MyAppName "TMPV"
#define MyAppVersion "1.0.0"
#define MyAppExeName "TMPV.exe"

[Setup]
AppId={{8F3A2C41-6B7D-4E9A-A1C2-7D5E10000001}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=Tzhanq
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=TMPV-Setup-{#Rid}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed={#ArchAllowed}
#ifdef ArchMode
ArchitecturesInstallIn64BitMode={#ArchMode}
#endif
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
UninstallDisplayIcon={app}\{#MyAppExeName}
SetupIconFile=..\src\TMPV\obj\app.ico

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "{#PublishDir}\*"; DestDir: "{app}"; Excludes: "TMPV-Setup-*.exe,TMPV-*.zip,TMPV.pdb"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Launch TMPV"; Flags: nowait postinstall skipifsilent

[Code]
function DotNetDesktop8Installed(): Boolean;
var
  Names: TArrayOfString;
  I: Integer;
begin
  Result := False;
  if RegGetSubkeyNames(HKLM, 'SOFTWARE\dotnet\Setup\InstalledVersions\{#DotNetArch}\sharedfx\Microsoft.WindowsDesktop.App', Names) then
  begin
    for I := 0 to GetArrayLength(Names) - 1 do
      if Copy(Names[I], 1, 2) = '8.' then
        Result := True;
  end;
  if (not Result) and RegGetSubkeyNames(HKCU, 'SOFTWARE\dotnet\Setup\InstalledVersions\{#DotNetArch}\sharedfx\Microsoft.WindowsDesktop.App', Names) then
  begin
    for I := 0 to GetArrayLength(Names) - 1 do
      if Copy(Names[I], 1, 2) = '8.' then
        Result := True;
  end;
end;

function InitializeSetup(): Boolean;
var
  ErrorCode: Integer;
begin
  Result := True;
  if not DotNetDesktop8Installed() then
  begin
    if MsgBox('TMPV needs the Microsoft .NET 8 Desktop Runtime (Windows {#DotNetArch}) to run.' + #13#10 +
              'Download it from the official Microsoft page:' + #13#10 +
              'https://dotnet.microsoft.com/en-us/download/dotnet/8.0' + #13#10 +
              '(choose .NET Desktop Runtime, Windows, {#DotNetArch} installer)' + #13#10#13#10 +
              'Open the download page now? Choose No to continue installing TMPV anyway.',
              mbInformation, MB_YESNO) = IDYES then
      ShellExec('open', 'https://dotnet.microsoft.com/en-us/download/dotnet/8.0', '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
  end;
end;
