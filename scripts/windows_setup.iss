; Compiled by package_release.py. Never record individual version files for
; automatic uninstall: a version may have been replaced by the app updater.
[Setup]
AppId=LiteText
AppName=LiteText
AppVersion={#ReleaseTag}
VersionInfoVersion={#CoreVersion}.0
VersionInfoProductTextVersion={#ReleaseTag}
DefaultDirName={localappdata}\Programs\LiteText
DisableDirPage=no
AppendDefaultDirName=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#Architecture}
ArchitecturesInstallIn64BitMode={#Architecture}
WizardStyle=modern
SetupIconFile=..\assets\app-icon.ico
UninstallDisplayIcon={app}\LiteText.exe
OutputBaseFilename=LiteText-Setup-{#PackageArch}
Compression=lzma2/fast
SolidCompression=yes
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimplified"; MessagesFile: "{#ChineseMessages}"

[CustomMessages]
english.Explorer=Add "Open with LiteText" to the file context menu
chinesesimplified.Explorer=在文件右键菜单中添加“使用 LiteText 打开”
english.OpenWith=Open with LiteText
chinesesimplified.OpenWith=使用 LiteText 打开
english.UnsafePath=Choose an empty folder or an existing LiteText installation.
chinesesimplified.UnsafePath=请选择空目录或已有的 LiteText 安装目录。
english.ActivationFailed=Unable to activate this version of LiteText. Close LiteText and run Setup again.
chinesesimplified.ActivationFailed=无法启用此版本的 LiteText。请关闭 LiteText 并重新运行安装程序。

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "contextmenu"; Description: "{cm:Explorer}"; Flags: unchecked

[Files]
Source: "{#Stage}\LiteText.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Portable}"; DestDir: "{app}\versions\{#ReleaseTag}"; DestName: "LiteText.exe"; Flags: ignoreversion uninsneveruninstall
Source: "{#Stage}\.litetext-version"; DestDir: "{app}\versions\{#ReleaseTag}"; Flags: ignoreversion uninsneveruninstall

[Icons]
Name: "{userprograms}\LiteText"; Filename: "{app}\LiteText.exe"
Name: "{userdesktop}\LiteText"; Filename: "{app}\LiteText.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\*\shell\LiteText"; ValueType: string; ValueData: "{cm:OpenWith}"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\LiteText"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\LiteText.exe"""; Flags: uninsdeletevalue; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\LiteText\command"; ValueType: string; ValueData: """{app}\LiteText.exe"" ""%1"""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: contextmenu

[Run]
Filename: "{app}\LiteText.exe"; Description: "{cm:LaunchProgram,LiteText}"; Flags: nowait postinstall skipifsilent; Check: Activated

[Code]
var
  ActivationOK: Boolean;

function GetAttributes(Path: String): LongWord;
  external 'GetFileAttributesW@kernel32.dll stdcall';
function ReplaceFileName(Source, Dest: String; Flags: LongWord): Boolean;
  external 'MoveFileExW@kernel32.dll stdcall';

function Plain(const Path: String; Directory: Boolean): Boolean;
var
  Attr: LongWord;
begin
  Attr := GetAttributes(Path);
  { Reject reparse points, including directory junctions. }
  Result := ((Attr and $400) = 0) and (((Attr and $10) <> 0) = Directory);
end;

function ReadTag(const Path: String): String;
var
  Bytes: AnsiString;
  Size, I: Integer;
  Tag: String;
begin
  Result := '';
  if not Plain(Path, False) then exit;
  if not FileSize(Path, Size) or (Size > 256) then exit;
  if not LoadStringFromFile(Path, Bytes) then exit;
  Tag := Utf8Decode(Bytes);
  while (Length(Tag) > 0) and (Pos(Copy(Tag, Length(Tag), 1), #13#10) > 0) do
    Delete(Tag, Length(Tag), 1);
  if (Tag = '') or (Copy(Tag, Length(Tag), 1) = '.') then exit;
  I := 1;
  if Tag[1] = 'v' then I := 2;
  if (I > Length(Tag)) or (Pos(Copy(Tag, I, 1), '0123456789') = 0) then exit;
  for I := 1 to Length(Tag) do
    if Pos(Tag[I], '0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.+-') = 0 then exit;
  Result := Tag;
end;

function OwnedVersion(const Folder, Tag: String): Boolean;
begin
  Result := (Tag <> '') and Plain(Folder, True) and
    (ReadTag(Folder + '\.litetext-version') = Tag) and Plain(Folder + '\LiteText.exe', False);
end;

function EmptyFolder(const Folder: String): Boolean;
var
  Entry: TFindRec;
begin
  Result := False;
  if not FindFirst(Folder + '\*', Entry) then exit;
  try
    repeat
      if (Entry.Name <> '.') and (Entry.Name <> '..') then exit;
    until not FindNext(Entry);
    Result := True;
  finally
    FindClose(Entry);
  end;
end;

function SafeDestination(const Root: String): Boolean;
var
  Versions, Tag, Target: String;
begin
  Result := True;
  if not FileOrDirExists(Root) then exit;
  Result := False;
  if not Plain(Root, True) then exit;
  if not EmptyFolder(Root) then begin
    Versions := Root + '\versions';
    if not Plain(Root + '\LiteText.exe', False) or not Plain(Versions, True) then exit;
    Tag := ReadTag(Root + '\current.txt');
    if not OwnedVersion(Versions + '\' + Tag, Tag) then exit;
    Target := Versions + '\{#ReleaseTag}';
    if FileOrDirExists(Target) and not OwnedVersion(Target, '{#ReleaseTag}') then exit;
  end;
  Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not SafeDestination(WizardDirValue) then Result := CustomMessage('UnsafePath');
end;

function Activated: Boolean;
begin
  Result := ActivationOK;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Root, Temp: String;
begin
  if CurStep <> ssPostInstall then exit;
  { Publish only after Setup has committed the payload and uninstall log.
    Same-volume MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH means
    no missing/truncated pointer, even if an older launcher is running. }
  Root := ExpandConstant('{app}');
  Temp := GenerateUniqueName(Root, '.tmp');
  if OwnedVersion(Root + '\versions\{#ReleaseTag}', '{#ReleaseTag}') and
     SaveStringToFile(Temp, Utf8Encode('{#ReleaseTag}'), False) then
    ActivationOK := ReplaceFileName(Temp, Root + '\current.txt', 9);
  if not ActivationOK then begin
    DeleteFile(Temp);
    SuppressibleMsgBox(CustomMessage('ActivationFailed'), mbError, MB_OK, IDOK);
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if not ActivationOK then Result := 10;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Root, Versions, Folder, Tag: String;
  Entry: TFindRec;
begin
  if CurUninstallStep <> usUninstall then exit;
  Root := ExpandConstant('{app}');
  Versions := Root + '\versions';
  if not Plain(Root, True) or not Plain(Versions, True) then exit;
  Tag := ReadTag(Root + '\current.txt');
  if OwnedVersion(Versions + '\' + Tag, Tag) then DeleteFile(Root + '\current.txt');
  if FindFirst(Versions + '\*', Entry) then begin
    try
      repeat
        Folder := Versions + '\' + Entry.Name;
        if (Entry.Name <> '.') and (Entry.Name <> '..') and OwnedVersion(Folder, Entry.Name) then begin
          if DeleteFile(Folder + '\LiteText.exe') then begin
            DeleteFile(Folder + '\.litetext-version');
            RemoveDir(Folder);  { empty only; never delete user files }
          end;
        end;
      until not FindNext(Entry);
    finally
      FindClose(Entry);
    end;
  end;
  RemoveDir(Versions);
end;
