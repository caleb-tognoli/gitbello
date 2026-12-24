; Windows installer, built by the Release workflow with Inno Setup 6:
;   python wizard_images.py <images>
;   iscc /DVersion=1.0.0 /DBuild=<folder of the exported app> /DImages=<images>
;        [/DGitUrl=<Git for Windows installer URL> /DGitSha256=<its SHA-256>] /O<output folder> installer.iss
; Installs for the current user (no administrator rights needed) and, unless unticked, puts
; the gitbello command (bin\gitbello.exe) on the user's PATH. gitbello needs git 2.40 or
; newer: when it isn't found, a page offers to download Git for Windows (the release pinned
; by GitUrl and checked against GitSha256) and runs its installer, which asks for
; administrator rights itself. Without GitUrl the page links to git-scm.com instead.

#define App "gitbello"
; The taskbar ID Godot gives the app's windows: Godot.<config/name>.<config/version.windows>
; in project.godot. Shortcuts and pins need the same one to share the window's button.
#define AppUserModelID "Godot.Gitbello.app"
#ifndef Version
	#define Version "0.0.0"
#endif
#ifndef Build
	#define Build "..\..\godot\build\windows"
#endif
#ifndef Images
	#define Images "..\..\build\wizard"
#endif

[Setup]
AppId={#App}
AppName={#App}
AppVersion={#Version}
AppVerName={#App} {#Version}
AppPublisher=Caleb Tognoli
AppPublisherURL=https://github.com/caleb-tognoli/gitbello
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
; %LOCALAPPDATA%\Programs, as installing for the current user
DefaultDirName={autopf}\{#App}
DisableProgramGroupPage=yes
DisableReadyPage=yes
; Tells open programs that PATH changed; the ticked tasks of an earlier install are kept
ChangesEnvironment=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
WizardImageFile={#Images}\side-164.bmp,{#Images}\side-192.bmp,{#Images}\side-246.bmp,{#Images}\side-273.bmp,{#Images}\side-328.bmp,{#Images}\side-383.bmp,{#Images}\side-410.bmp
WizardSmallImageFile={#Images}\corner-55.bmp,{#Images}\corner-64.bmp,{#Images}\corner-69.bmp,{#Images}\corner-83.bmp,{#Images}\corner-92.bmp,{#Images}\corner-110.bmp,{#Images}\corner-119.bmp,{#Images}\corner-138.bmp
WizardImageAlphaFormat=defined
SetupIconFile=..\..\godot\themes\branding\icon.ico
UninstallDisplayIcon={app}\{#App}.exe
UninstallDisplayName={#App}
OutputBaseFilename={#App}-{#Version}-windows-setup
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"

[Messages]
; Choosing the tasks is the last step before installing, see CurPageChanged
en.SelectTasksLabel2=Select the additional tasks you would like Setup to perform while installing [name], then click Install.
it.SelectTasksLabel2=Seleziona le attività aggiuntive da eseguire durante l'installazione di [name], quindi seleziona "Installa".

[CustomMessages]
en.GitCaption=Git
en.GitDescription=gitbello needs Git 2.40 or newer
en.GitMissing=Git wasn't found on this computer.
en.GitTooOld=Git %1 is installed, but gitbello needs 2.40 or newer.
en.GitOffer=Download and install Git for Windows (about 70 MB)
en.GitManual=Install Git for Windows from https://git-scm.com/download/win before you open gitbello.
en.GitInstalling=Installing Git for Windows...
en.GitFailed=Git for Windows wasn't installed (%1). Install it from https://git-scm.com/download/win before you open gitbello.
it.GitCaption=Git
it.GitDescription=gitbello richiede Git 2.40 o successivo
it.GitMissing=Git non è installato su questo computer.
it.GitTooOld=È installato Git %1, ma gitbello richiede la versione 2.40 o successiva.
it.GitOffer=Scarica e installa Git for Windows (circa 70 MB)
it.GitManual=Installa Git for Windows da https://git-scm.com/download/win prima di aprire gitbello.
it.GitInstalling=Installazione di Git for Windows...
it.GitFailed=Git for Windows non è stato installato (%1). Installalo da https://git-scm.com/download/win prima di aprire gitbello.
en.PathTask=Add the gitbello command to PATH
it.PathTask=Aggiungi il comando gitbello al PATH

[Tasks]
Name: "path"; Description: "{cm:PathTask}"

[Files]
Source: "{#Build}\{#App}.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Build}\gitbello_gdext.dll"; DestDir: "{app}"; Flags: ignoreversion
; The helper git and ssh run for sign-in prompts
Source: "{#Build}\gitbello-askpass.exe"; DestDir: "{app}"; Flags: ignoreversion
; The gitbello command, in a folder of its own: PATH gets nothing else
Source: "{#Build}\bin\{#App}.exe"; DestDir: "{app}\bin"; Flags: ignoreversion; AfterInstall: UpdatePath

[Icons]
Name: "{autoprograms}\{#App}"; Filename: "{app}\{#App}.exe"; AppUserModelID: "{#AppUserModelID}"; AfterInstall: UpdateTaskbarPins

[Run]
Filename: "{app}\{#App}.exe"; Description: "{cm:LaunchProgram,{#App}}"; Flags: nowait postinstall skipifsilent

[Code]
// Taskbar pins: up to 1.4.0 the taskbar ID held the version, and a pin keeps the ID it was
// made with, so the updated app would open on a second button.
const
	CLSID_ShellLink = '{00021401-0000-0000-C000-000000000046}';
	STGM_READWRITE = 2;
	VT_LPWSTR = 31;
	SHCNE_UPDATEITEM = $2000;
	SHCNF_PATHW = 5;

type
	TPropertyKey = record
		FmtID: TGUID;
		Pid: Cardinal;
	end;

	// PROPVARIANT holding a string, as 32-bit Setup lays it out
	TPropString = record
		VarType, Reserved1, Reserved2, Reserved3: Word;
		Value: String;
		Padding: Cardinal;
	end;

	IPropertyStore = interface(IUnknown)
		'{886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}'
		function GetCount(out Count: Cardinal): HResult;
		function GetAt(Index: Cardinal; out Key: TPropertyKey): HResult;
		function GetValue(var Key: TPropertyKey; out Value: TPropString): HResult;
		function SetValue(var Key: TPropertyKey; var Value: TPropString): HResult;
		function Commit: HResult;
	end;

	IPersist = interface(IUnknown)
		'{0000010C-0000-0000-C000-000000000046}'
		function GetClassID(var ClassID: TGUID): HResult;
	end;

	IPersistFile = interface(IPersist)
		'{0000010B-0000-0000-C000-000000000046}'
		function IsDirty: HResult;
		function Load(FileName: String; Mode: Longint): HResult;
		function Save(FileName: String; Remember: BOOL): HResult;
		function SaveCompleted(FileName: String): HResult;
		function GetCurFile(out FileName: String): HResult;
	end;

procedure SHChangeNotify(Event: Longint; Flags: Cardinal; Item1: String; Item2: Cardinal);
	external 'SHChangeNotify@shell32.dll stdcall';

// Edits the shortcut in place: deleting and recreating it could unpin the app
procedure SetShortcutID(Shortcut: String);
var
	Link: IUnknown;
	Persist: IPersistFile;
	Store: IPropertyStore;
	Key: TPropertyKey;
	Value: TPropString;
begin
	Link := CreateComObject(StringToGUID(CLSID_ShellLink));
	Persist := IPersistFile(Link);
	OleCheck(Persist.Load(Shortcut, STGM_READWRITE));
	Store := IPropertyStore(Link);
	// PKEY_AppUserModel_ID
	Key.FmtID := StringToGUID('{9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}');
	Key.Pid := 5;
	Value.VarType := VT_LPWSTR;
	Value.Value := '{#AppUserModelID}';
	OleCheck(Store.SetValue(Key, Value));
	OleCheck(Store.Commit);
	OleCheck(Persist.Save(Shortcut, True));
	SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Shortcut, 0);
end;

// Gives the shortcuts in Folder that open Exe the app's taskbar ID
procedure UpdatePinsIn(Folder, Exe: String);
var
	Found: TFindRec;
	Shell: Variant;
	Target: String;
begin
	if not FindFirst(Folder + '\*.lnk', Found) then
		Exit;
	try
		Shell := CreateOleObject('WScript.Shell');
		repeat
			// A pin that can't be read or changed must not stop the installation
			try
				Target := Shell.CreateShortcut(Folder + '\' + Found.Name).TargetPath;
				if CompareText(Target, Exe) = 0 then
					SetShortcutID(Folder + '\' + Found.Name);
			except
				Log('Taskbar pin ' + Found.Name + ': ' + GetExceptionMessage());
			end;
		until not FindNext(Found);
	finally
		FindClose(Found);
	end;
end;

procedure UpdateTaskbarPins();
begin
	try
		UpdatePinsIn(ExpandConstant('{userappdata}\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'),
			ExpandConstant('{app}\{#App}.exe'));
	except
		Log('Taskbar pins: ' + GetExceptionMessage());
	end;
end;

// The gitbello command's folder on the user's PATH

// Path without Dir, whatever its case or a closing backslash
function WithoutDir(Path, Dir: String): String;
var
	Part: String;
	Cut: Integer;
begin
	Result := '';
	while Path <> '' do
	begin
		Cut := Pos(';', Path);
		if Cut = 0 then
			Cut := Length(Path) + 1;
		Part := Copy(Path, 1, Cut - 1);
		Path := Copy(Path, Cut + 1, Length(Path));
		if (Part <> '') and (CompareText(RemoveBackslash(Part), Dir) <> 0) then
		begin
			if Result <> '' then
				Result := Result + ';';
			Result := Result + Part;
		end;
	end;
end;

// Puts the command's folder at the end of the user's PATH, or takes it out
procedure SetOnPath(Wanted: Boolean);
var
	Old, New, Dir: String;
begin
	Dir := ExpandConstant('{app}\bin');
	// A PATH that is there but can't be read is left alone
	if not RegQueryStringValue(HKCU, 'Environment', 'Path', Old) then
	begin
		if RegValueExists(HKCU, 'Environment', 'Path') then
			Exit;
		Old := '';
	end;
	if Wanted = (WithoutDir(Old, Dir) <> WithoutDir(Old, '')) then
		Exit;
	if not Wanted then
		New := WithoutDir(Old, Dir)
	else if (Old = '') or (Old[Length(Old)] = ';') then
		New := Old + Dir
	else
		New := Old + ';' + Dir;
	if not RegWriteExpandStringValue(HKCU, 'Environment', 'Path', New) then
		Log('PATH could not be changed');
end;

procedure UpdatePath();
begin
	SetOnPath(WizardIsTaskSelected('path'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
	if CurUninstallStep = usUninstall then
		SetOnPath(False);
end;

// Git
const
	MinMajor = 2;
	MinMinor = 40;

var
	GitPage: TInputOptionWizardPage;
#ifdef GitUrl
	DownloadPage: TDownloadWizardPage;
#endif
	// The version of the git found, empty when there is none
	FoundGit: String;
	GitOk: Boolean;

// "git version 2.47.1.windows.1" -> major and minor; false when it isn't that
function ParseGitVersion(Output: String; var Major, Minor: Integer): Boolean;
var
	Rest: String;
	Dot: Integer;
begin
	Result := False;
	Dot := Pos('git version ', Output);
	if Dot = 0 then
		Exit;
	Rest := Trim(Copy(Output, Dot + Length('git version '), 40));
	Dot := Pos('.', Rest);
	if Dot = 0 then
		Exit;
	Major := StrToIntDef(Copy(Rest, 1, Dot - 1), -1);
	Rest := Copy(Rest, Dot + 1, 40);
	Dot := Pos('.', Rest);
	if Dot = 0 then
		Dot := Length(Rest) + 1;
	Minor := StrToIntDef(Copy(Rest, 1, Dot - 1), -1);
	Result := (Major >= 0) and (Minor >= 0);
end;

// Runs `<Git> --version`; true with its version when it runs
function RunGitVersion(Git: String; var Version: String; var Major, Minor: Integer): Boolean;
var
	OutFile: String;
	Output: AnsiString;
	Code: Integer;
begin
	Result := False;
	OutFile := ExpandConstant('{tmp}\git-version.txt');
	DeleteFile(OutFile);
	if Exec(ExpandConstant('{cmd}'), '/C "' + Git + ' --version > "' + OutFile + '" 2>nul"', '',
		SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0)
		and LoadStringFromFile(OutFile, Output) and ParseGitVersion(String(Output), Major, Minor) then
	begin
		Version := IntToStr(Major) + '.' + IntToStr(Minor);
		Result := True;
	end;
end;

// Looks where gitbello does: PATH, then where Git for Windows installs
procedure FindGit();
var
	Candidates: array of String;
	Version: String;
	Major, Minor, I: Integer;
begin
	SetArrayLength(Candidates, 3);
	Candidates[0] := 'git';
	Candidates[1] := '"' + ExpandConstant('{commonpf64}\Git\cmd\git.exe') + '"';
	Candidates[2] := '"' + ExpandConstant('{localappdata}\Programs\Git\cmd\git.exe') + '"';
	FoundGit := '';
	GitOk := False;
	for I := 0 to GetArrayLength(Candidates) - 1 do
		if RunGitVersion(Candidates[I], Version, Major, Minor) then
		begin
			if (Major > MinMajor) or ((Major = MinMajor) and (Minor >= MinMinor)) then
			begin
				GitOk := True;
				Exit;
			end;
			if FoundGit = '' then
				FoundGit := Version;
		end;
end;

procedure InitializeWizard();
var
	Found: String;
begin
	FindGit();
	if FoundGit = '' then
		Found := CustomMessage('GitMissing')
	else
		Found := FmtMessage(CustomMessage('GitTooOld'), [FoundGit]);
#ifdef GitUrl
	GitPage := CreateInputOptionPage(wpWelcome, CustomMessage('GitCaption'),
		CustomMessage('GitDescription'), Found, False, False);
	GitPage.Add(CustomMessage('GitOffer'));
	GitPage.Values[0] := True;
	DownloadPage := CreateDownloadPage(SetupMessage(msgWizardPreparing),
		SetupMessage(msgPreparingDesc), nil);
#else
	GitPage := CreateInputOptionPage(wpWelcome, CustomMessage('GitCaption'),
		CustomMessage('GitDescription'), Found + #13#10#13#10 + CustomMessage('GitManual'),
		False, False);
#endif
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
	Result := (PageID = GitPage.ID) and (GitOk or WizardSilent());
end;

// With no Ready page, choosing the tasks is the last step before installing
procedure CurPageChanged(CurPageID: Integer);
begin
	if CurPageID = wpSelectTasks then
		WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

#ifdef GitUrl
function WantsGit(): Boolean;
begin
	Result := not GitOk and not WizardSilent() and GitPage.Values[0];
end;

// Downloads Git for Windows on Install; a failed download leaves gitbello to install alone
function NextButtonClick(CurPageID: Integer): Boolean;
begin
	Result := True;
	if (CurPageID <> wpSelectTasks) or not WantsGit() then
		Exit;
	DownloadPage.Clear();
	DownloadPage.Add('{#GitUrl}', 'git-setup.exe', '{#GitSha256}');
	DownloadPage.Show();
	try
		try
			DownloadPage.Download();
		except
			GitPage.Values[0] := False;
			if not DownloadPage.AbortedByUser then
				SuppressibleMsgBox(FmtMessage(CustomMessage('GitFailed'), [GetExceptionMessage()]),
					mbError, MB_OK, IDOK);
		end;
	finally
		DownloadPage.Hide();
	end;
end;

// Runs the Git installer once gitbello is in place. ShellExec, unlike Exec, lets it
// ask for administrator rights.
procedure CurStepChanged(CurStep: TSetupStep);
var
	Code: Integer;
	Reason: String;
begin
	if (CurStep <> ssPostInstall) or not WantsGit() then
		Exit;
	WizardForm.StatusLabel.Caption := CustomMessage('GitInstalling');
	if not ShellExec('', ExpandConstant('{tmp}\git-setup.exe'),
		'/SILENT /NORESTART /SUPPRESSMSGBOXES /SP-', '', SW_SHOW, ewWaitUntilTerminated, Code) then
		Reason := SysErrorMessage(Code)
	else if Code <> 0 then
		Reason := 'exit code ' + IntToStr(Code)
	else
		Exit;
	SuppressibleMsgBox(FmtMessage(CustomMessage('GitFailed'), [Reason]), mbError, MB_OK, IDOK);
end;
#endif
