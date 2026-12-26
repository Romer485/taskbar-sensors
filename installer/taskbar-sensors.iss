; Compilar con publicar.ps1, que pasa la versión de Cargo.toml.
#ifndef Version
  #error Falta /DVersion=x.y.z
#endif
#define Exe "taskbar-sensors.exe"

[Setup]
AppId={{B0B5B0C6-6E0B-4B0F-9B53-2A7C7B1E4D20}
AppName=Taskbar Sensors
AppVersion={#Version}
AppVerName=Taskbar Sensors {#Version}
AppPublisher=Romer485
AppPublisherURL=https://github.com/Romer485/taskbar-sensors
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Taskbar Sensors
DisableDirPage=yes
DisableProgramGroupPage=yes
; El programa corre elevado: su carpeta solo debe poder cambiarla un administrador.
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\dist
OutputBaseFilename=TaskbarSensors-Setup-x64
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#Exe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
UsedUserAreasWarning=no

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "autostart"; Description: "Iniciar con Windows"; Check: IsFreshInstall

[Files]
Source: "..\target\release\{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\AMDFamily17.bin"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\IntelMSR.bin"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Taskbar Sensors"; Filename: "{app}\{#Exe}"

[Run]
; En una actualización se respeta lo que el usuario haya elegido en Configuración.
Filename: "{app}\{#Exe}"; Parameters: "--autostart-on"; Tasks: autostart; Check: IsFreshInstall; Flags: runhidden
Filename: "{app}\{#Exe}"; Parameters: "--from-task"; Flags: nowait runascurrentuser

[UninstallRun]
Filename: "{app}\{#Exe}"; Parameters: "--quit"; RunOnceId: "Quit"; Flags: runhidden
Filename: "{app}\{#Exe}"; Parameters: "--autostart-off"; RunOnceId: "Autostart"; Flags: runhidden

[UninstallDelete]
Type: files; Name: "{localappdata}\taskbar-sensors\config.json"
Type: dirifempty; Name: "{localappdata}\taskbar-sensors"

[Code]
var
  Fresh: Boolean;

function InitializeSetup: Boolean;
begin
  Fresh := not RegKeyExists(HKLM64, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B0B5B0C6-6E0B-4B0F-9B53-2A7C7B1E4D20}_is1');
  Result := True;
end;

function IsFreshInstall: Boolean;
begin
  Result := Fresh;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\{#Exe}')) then
    if not Exec(ExpandConstant('{app}\{#Exe}'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
      Result := 'Taskbar Sensors sigue abierto. Ciérralo desde su menú y vuelve a intentarlo.';
end;
