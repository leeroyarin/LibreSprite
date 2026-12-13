; SPDX-License-Identifier: GPL-2.0-only
#define Product "Pixelee Studio"
#define AppIdentifier "io.github.leeroyarin.pixeleestudio"

[Setup]
AppId={#AppIdentifier}
AppName={#Product}
AppVersion={#Version}
AppPublisher=Pixelee Studio contributors
AppPublisherURL=https://github.com/leeroyarin/LibreSprite
DefaultDirName={localappdata}\Programs\Pixelee Studio
DefaultGroupName={#Product}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
UninstallDisplayIcon={app}\pixelee-studio.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#PayloadDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Pixelee Studio"; Filename: "{app}\pixelee-studio.exe"; WorkingDir: "{app}"

[Registry]
Root: HKCU; Subkey: "Software\Classes\{#AppIdentifier}.Sprite"; ValueType: string; ValueData: "Pixelee Studio sprite"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#AppIdentifier}.Sprite\DefaultIcon"; ValueType: string; ValueData: "{app}\pixelee-studio.exe,0"
Root: HKCU; Subkey: "Software\Classes\{#AppIdentifier}.Sprite\shell\open\command"; ValueType: string; ValueData: """{app}\pixelee-studio.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\.ase\OpenWithProgids"; ValueType: string; ValueName: "{#AppIdentifier}.Sprite"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.aseprite\OpenWithProgids"; ValueType: string; ValueName: "{#AppIdentifier}.Sprite"; ValueData: ""; Flags: uninsdeletevalue
