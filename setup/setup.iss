; The installer. build.ps1 beside this file passes Version, Bin and Out.
; With Try set it needs no administrator and adds no shortcuts, for tests.
#define App "Stowaway"
; Not stowaway.exe: there is a game that is called that, and Discord would say
; that it is being played.
#define Exe "stowaway-app.exe"

[Setup]
#ifdef Try
AppId=Stowaway Setup Test
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Stowaway Setup Test
OutputBaseFilename=Stowaway Setup Test
#else
AppId=Stowaway
; Program Files, where only an administrator can swap the program's files.
PrivilegesRequired=admin
DefaultDirName={autopf}\{#App}
OutputBaseFilename=Stowaway Setup {#Version}
#endif
DisableDirPage=yes
UsePreviousAppDir=no
AppName={#App}
AppVersion={#Version}
AppVerName={#App} {#Version}
AppPublisher=Stowaway contributors
VersionInfoVersion={#Version}
VersionInfoDescription={#App} Setup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#Out}
SetupIconFile=..\assets\stowaway.ico
UninstallDisplayIcon={app}\{#Exe}
WizardStyle=modern dynamic
WizardImageFile=wizard.png
WizardSmallImageFile=wizard-small.png
WizardImageFileDynamicDark=wizard.png
WizardSmallImageFileDynamicDark=wizard-small.png
DisableWelcomePage=no
DisableProgramGroupPage=yes
Compression=lzma2/ultra64
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel1=Welcome to [name]
WelcomeLabel2=[name] shows what is filling up your PC and explains, in plain English, what each part is and whether you can delete it.

#ifndef Try
[Tasks]
Name: "desktop"; Description: "Put a shortcut on the desktop"; Flags: unchecked

[Icons]
Name: "{autoprograms}\{#App}"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\{#App}"; Filename: "{app}\{#Exe}"; Tasks: desktop
#endif

[Files]
Source: "{#Bin}\stowaway.exe"; DestDir: "{app}"; DestName: "{#Exe}"; Flags: ignoreversion
; What it was called before 1.1.2. Shortcuts can still lead there, and it opens
; the one above.
Source: "{#Bin}\stowaway.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: HasOldName
Source: "..\LICENSE.txt"; DestDir: "{app}"; DestName: "Licence.txt"; Flags: ignoreversion
Source: "library-licences.txt"; DestDir: "{app}"; DestName: "Library licences.txt"; Flags: ignoreversion

[InstallDelete]
; Versions before 0.5 needed it to show their window.
Type: files; Name: "{app}\WebView2Loader.dll"

[Run]
; Opened by the person signed in, not as administrator.
Filename: "{app}\{#Exe}"; Description: "Open {#App}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; Started by Stowaway itself to update: opens the new one. File Explorer does
; that with ordinary rights, which the setup itself no longer knows then.
Filename: "{win}\explorer.exe"; Parameters: """{app}\{#Exe}"""; Flags: nowait; Check: Updating

#ifndef Try
[UninstallRun]
; Settings, what was remembered of earlier scans and the window's cache. Not
; deleted from here: with an administrator's rights that could be led astray.
Filename: "{app}\{#Exe}"; Parameters: "--remove-data"; RunOnceId: "data"
#endif

[Code]
function HasOldName: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\stowaway.exe'));
end;

function Updating: Boolean;
begin
  Result := ExpandConstant('{param:update|no}') = 'yes';
end;
