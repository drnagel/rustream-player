; Instalador de Rustream Player para Windows (Inno Setup 6).
; Lo usa la CI de releases: iscc /DAppVersion=x.y.z /DSourceDir=carpeta /DOutputDir=carpeta rustream.iss
; SourceDir tiene que contener rustream-player.exe, libmpv-2.dll, vulkan-1.dll, LICENSE y THIRD-PARTY-NOTICES.md.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\windows"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
AppId={{8C3E3B1E-6E2B-4C55-9C1A-52A7F1D0B7E4}
AppName=Rustream Player
AppVersion={#AppVersion}
AppPublisher=Rustream
AppPublisherURL=https://github.com/drnagel/rustream-player
DefaultDirName={autopf}\Rustream Player
DefaultGroupName=Rustream Player
DisableProgramGroupPage=yes
; Se instala para el usuario actual sin pedir permisos de administrador (se puede elegir para todos).
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=Rustream-Player-{#AppVersion}-windows-x64-setup
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\rustream-player.exe
LicenseFile={#SourceDir}\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\rustream-player.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\vulkan-1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\icons\icon.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Rustream Player"; Filename: "{app}\rustream-player.exe"; IconFilename: "{app}\icon.ico"
Name: "{autodesktop}\Rustream Player"; Filename: "{app}\rustream-player.exe"; IconFilename: "{app}\icon.ico"; Tasks: desktopicon

[Registry]
; rustream:// siempre abre Rustream (stremio:// es opcional y se activa desde Ajustes).
Root: HKA; Subkey: "Software\Classes\rustream"; ValueType: string; ValueName: ""; ValueData: "URL:Rustream Protocol"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\rustream"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\rustream\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\icon.ico"
Root: HKA; Subkey: "Software\Classes\rustream\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\rustream-player.exe"" ""%1"""

[Run]
Filename: "{app}\rustream-player.exe"; Description: "{cm:LaunchProgram,Rustream Player}"; Flags: nowait postinstall skipifsilent
; Actualización desde la app: instala en silencio con /relaunch=1 y vuelve a abrir Rustream.
Filename: "{app}\rustream-player.exe"; Flags: nowait; Check: Relaunch

[Code]
function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;
