; Installer für SynqX (Inno Setup 6), früher „iPhoneSpiegel“
; Wird von paket-bauen.bat aufgerufen. Ergebnis: paket\Ausgabe\SynqX-Setup-<Version>.exe

#define AppName "SynqX"
#define AppVersion "2.1.0"

[Setup]
AppId={{6C1E0B5A-3F2D-4E8B-9A41-1F0D7E2C5B93}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Emin
DefaultDirName={code:InstallDir}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=Ausgabe
OutputBaseFilename=SynqX-Setup-{#AppVersion}
SetupIconFile=..\crates\app\icon.ico
UninstallDisplayIcon={app}\SynqX.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
LicenseFile=dist\LICENSE.txt
CloseApplications=yes
; Update: gleiche AppId → neue Version ersetzt die alte. Einstellungen und gekoppelte iPhones
; bleiben erhalten (%APPDATA%\SynqX; die App übernimmt beim ersten Start %APPDATA%\iPhoneSpiegel).
; Ordner: bisheriger Installationsort, außer er heißt noch „iPhoneSpiegel“ – dann zieht die App
; nach „…\SynqX“ um und der alte Ordner wird entfernt (siehe InstallDir und OldInstallWeg).
UsePreviousAppDir=no
; Startmenü-Ordner nicht vom alten Namen übernehmen
UsePreviousGroup=no
UsePreviousTasks=yes
AppVerName={#AppName} {#AppVersion}
VersionInfoVersion={#AppVersion}

[Languages]
; Sprache des Setups wird automatisch nach der Windows-Sprache gewählt; die App übernimmt sie (sprache.txt)
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
de.DesktopIcon=Verknüpfung auf dem Desktop anlegen
en.DesktopIcon=Create a desktop shortcut
de.Extra=Zusätzlich:
en.Extra=Additional:
de.Uninstall={#AppName} deinstallieren
en.Uninstall=Uninstall {#AppName}
de.StartNow={#AppName} jetzt starten
en.StartNow=Start {#AppName} now

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:Extra}"

[InstallDelete]
; alte Programmdateien entfernen, damit keine veralteten DLLs liegen bleiben
Type: files; Name: "{app}\*.dll"
; Verknüpfungen aus der Zeit vor der Umbenennung (iPhoneSpiegel)
Type: filesandordirs; Name: "{autoprograms}\iPhoneSpiegel"
Type: files; Name: "{autodesktop}\iPhoneSpiegel.lnk"
Type: files; Name: "{commondesktop}\iPhoneSpiegel.lnk"

[Files]
Source: "dist\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\SynqX.exe"
Name: "{group}\{cm:Uninstall}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\SynqX.exe"; Tasks: desktopicon

[Run]
; Firewall: AirPlay-Empfang nur im privaten Heimnetz erlauben (nicht in öffentlichen Netzen)
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel AirPlay"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel Android"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SynqX AirPlay"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SynqX Android"""; Flags: runhidden
; alte Regeln für die Programme entfernen, auch Blockier-Regeln von einer weggeklickten Windows-Nachfrage
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\airplay-bridge.exe"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\SynqX.exe"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""SynqX AirPlay"" dir=in action=allow program=""{app}\airplay-bridge.exe"" enable=yes profile=private"; Flags: runhidden
; iPhone/iPad per USB-Kabel: Windows stuft das Netz des Persönlichen Hotspots meist als „Öffentlich“ ein. Freigabe
; darum für alle Profile, aber nur für 172.20.10.1 – das ist immer das Gerät, das den Hotspot bereitstellt.
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""SynqX AirPlay USB"" dir=in action=allow program=""{app}\airplay-bridge.exe"" enable=yes profile=any remoteip=172.20.10.1"; Flags: runhidden
; Android kabellos: adb sucht Handys per mDNS im WLAN (nur privates Netz)
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\android\adb.exe"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""SynqX Android"" dir=in action=allow program=""{app}\android\adb.exe"" enable=yes profile=private"; Flags: runhidden
; Kabel ohne Hotspot: nur wenn es eingeschaltet ist, den Dienst auf die neue Version bringen
Filename: "{app}\synqx-kabel.exe"; Parameters: "aktualisieren"; Flags: runhidden
Filename: "{app}\SynqX.exe"; Description: "{cm:StartNow}"; Flags: nowait postinstall skipifsilent
; automatisches Update aus der App (still): danach die App wieder starten
Filename: "{app}\SynqX.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallDelete]
Type: files; Name: "{app}\sprache.txt"

[UninstallRun]
; Kabel ohne Hotspot: Dienst entfernen und das iPad/iPhone zurücksetzen (tut nichts, wenn es nie an war)
Filename: "{app}\synqx-kabel.exe"; Parameters: "entfernen"; Flags: runhidden skipifdoesntexist; RunOnceId: "KabelWeg"
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im airplay-bridge.exe"; Flags: runhidden; RunOnceId: "KillBridge"
Filename: "{app}\android\adb.exe"; Parameters: "kill-server"; Flags: runhidden skipifdoesntexist; RunOnceId: "KillAdb"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SynqX AirPlay"""; Flags: runhidden; RunOnceId: "DelFirewall"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SynqX AirPlay USB"""; Flags: runhidden; RunOnceId: "DelFirewallUsb"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SynqX Android"""; Flags: runhidden; RunOnceId: "DelFirewallAndroid"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\airplay-bridge.exe"""; Flags: runhidden; RunOnceId: "DelFirewallProg"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\android\adb.exe"""; Flags: runhidden; RunOnceId: "DelFirewallAdb"

[Messages]
en.FinishedLabel=SynqX is installed.%n%nHow to connect your iPhone or iPad:%n1. iPhone/iPad and PC on the same Wi-Fi/home network.%n2. On the iPhone/iPad: Control Center → Screen Mirroring → SynqX.%n3. Enter the PIN shown in the app window.%n%nImportant: the PC's network must be set to "Private" in Windows.
de.FinishedLabel=SynqX ist installiert.%n%nSo verbindest du dein iPhone oder iPad:%n1. iPhone/iPad und PC im selben WLAN/Heimnetz.%n2. Am iPhone/iPad: Kontrollzentrum → Bildschirmsynchronisierung → SynqX.%n3. Die PIN aus dem App-Fenster eingeben.%n%nWichtig: Das Netzwerk am PC muss in Windows als „Privat“ eingestellt sein.

[Code]
// Sprache des Setups für die App merken (die App liest {app}\sprache.txt, solange im Menü „Automatisch“ gewählt ist)
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SaveStringToFile(ExpandConstant('{app}\sprache.txt'), ActiveLanguage, False);
end;

// Umbenennung: Installation aus der Zeit als „iPhoneSpiegel“ (z. B. C:\Program Files\iPhoneSpiegel)
// entfernen, die neue Version landet in …\SynqX. Einstellungen in %APPDATA% bleiben unberührt.
function PreviousDir(): String;
begin
  Result := '';
  if not RegQueryStringValue(HKLM64, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6C1E0B5A-3F2D-4E8B-9A41-1F0D7E2C5B93}_is1', 'InstallLocation', Result) then
    Result := '';
  Result := RemoveBackslash(Result);
end;

function InstallDir(Param: String): String;
begin
  Result := PreviousDir();
  if (Result = '') or (Pos('iphonespiegel', Lowercase(Result)) > 0) then
    Result := ExpandConstant('{autopf}\{#AppName}');
end;

procedure OldInstallWeg();
var
  Old: String;
  Code: Integer;
begin
  Old := PreviousDir();
  if (Old = '') or (Pos('iphonespiegel', Lowercase(Old)) = 0) then
    exit;
  if CompareText(Old, RemoveBackslash(ExpandConstant('{app}'))) = 0 then
    exit;
  if FileExists(Old + '\android\adb.exe') then
    Exec(Old + '\android\adb.exe', 'kill-server', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(300);
  DelTree(Old, True, True, True);
end;

// Vor dem Installieren laufende App und AirPlay-Dienst beenden (z. B. beim Update)
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  // erst bitten, dann erzwingen: So räumt die App noch auf (Symbol im Infobereich, Verbindung zum Handy)
  if Exec(ExpandConstant('{sys}\taskkill.exe'), '/im SynqX.exe', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then
    Sleep(1500);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im SynqX.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im iPhoneSpiegel.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im airplay-bridge.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  // ADB-Dienst der App beenden, sonst kann adb.exe nicht ersetzt werden
  if FileExists(ExpandConstant('{app}\android\adb.exe')) then
    Exec(ExpandConstant('{app}\android\adb.exe'), 'kill-server', '', SW_HIDE, ewWaitUntilTerminated, Code);
  OldInstallWeg();
  Sleep(300);
  Result := '';
end;
