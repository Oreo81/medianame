; Installateur Windows de medianame (Inno Setup 6).
; Compilation : ISCC.exe /DMyAppVersion=0.1.0 installer\medianame.iss  (après cargo build --release)

#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif

[Setup]
AppId={{8F3B2C71-4E5A-4B8E-9C3D-6A1F2E7B9D40}
AppName=medianame
AppVersion={#MyAppVersion}
AppPublisher=Oreo81
AppPublisherURL=https://github.com/Oreo81/medianame
AppSupportURL=https://github.com/Oreo81/medianame/issues
AppUpdatesURL=https://github.com/Oreo81/medianame/releases
DefaultDirName={autopf}\medianame
DefaultGroupName=medianame
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=medianame-setup-{#MyAppVersion}
SetupIconFile=..\assets\medianame.ico
UninstallDisplayIcon={app}\medianame-gui.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; installation pour l'utilisateur seul (sans droits admin) ou pour tous
PrivilegesRequiredOverridesAllowed=dialog

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "contextmenu"; Description: "Ajouter « Renommer avec medianame » au menu clic droit de l'Explorateur"; GroupDescription: "Intégration :"

[Files]
Source: "..\target\release\medianame-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\medianame.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\medianame"; Filename: "{app}\medianame-gui.exe"
Name: "{autodesktop}\medianame"; Filename: "{app}\medianame-gui.exe"; Tasks: desktopicon

[Run]
; menu clic droit, pour l'utilisateur qui installe (HKCU) ; désactivable dans les Réglages
Filename: "{app}\medianame-gui.exe"; Parameters: "--register-shell"; Tasks: contextmenu; Flags: runhidden runasoriginaluser waituntilterminated
Filename: "{app}\medianame-gui.exe"; Description: "{cm:LaunchProgram,medianame}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\medianame-gui.exe"; Parameters: "--unregister-shell"; Flags: runhidden waituntilterminated; RunOnceId: "UnregisterShell"
