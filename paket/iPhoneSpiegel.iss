; Installer für iPhoneSpiegel (Inno Setup 6)
; Wird von paket-bauen.bat aufgerufen. Ergebnis: paket\Ausgabe\iPhoneSpiegel-Setup-1.3.2.exe

#define AppName "iPhoneSpiegel"
#define AppVersion "1.3.2"

[Setup]
AppId={{6C1E0B5A-3F2D-4E8B-9A41-1F0D7E2C5B93}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Emin
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=Ausgabe
OutputBaseFilename=iPhoneSpiegel-Setup-{#AppVersion}
SetupIconFile=..\crates\app\icon.ico
UninstallDisplayIcon={app}\iPhoneSpiegel.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
LicenseFile=dist\LICENSE.txt
CloseApplications=yes
; Update: gleiche AppId → neue Version ersetzt die alte im selben Ordner, Einstellungen
; (%APPDATA%\iPhoneSpiegel) und gekoppelte iPhones bleiben erhalten
UsePreviousAppDir=yes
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
de.StartNow=iPhoneSpiegel jetzt starten
en.StartNow=Start iPhoneSpiegel now

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:Extra}"

[InstallDelete]
; alte Programmdateien entfernen, damit keine veralteten DLLs liegen bleiben
Type: files; Name: "{app}\*.dll"

[Files]
Source: "dist\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\iPhoneSpiegel.exe"
Name: "{group}\{cm:Uninstall}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\iPhoneSpiegel.exe"; Tasks: desktopicon

[Run]
; Firewall: AirPlay-Empfang nur im privaten Heimnetz erlauben (nicht in öffentlichen Netzen)
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel AirPlay"""; Flags: runhidden
; alte Regeln für die Programme entfernen, auch Blockier-Regeln von einer weggeklickten Windows-Nachfrage
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\airplay-bridge.exe"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\iPhoneSpiegel.exe"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""iPhoneSpiegel AirPlay"" dir=in action=allow program=""{app}\airplay-bridge.exe"" enable=yes profile=private"; Flags: runhidden
; Android kabellos: adb sucht Handys per mDNS im WLAN (nur privates Netz)
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\android\adb.exe"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""iPhoneSpiegel Android"" dir=in action=allow program=""{app}\android\adb.exe"" enable=yes profile=private"; Flags: runhidden
Filename: "{app}\iPhoneSpiegel.exe"; Description: "{cm:StartNow}"; Flags: nowait postinstall skipifsilent
; automatisches Update aus der App (still): danach die App wieder starten
Filename: "{app}\iPhoneSpiegel.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallDelete]
Type: files; Name: "{app}\sprache.txt"

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im airplay-bridge.exe"; Flags: runhidden; RunOnceId: "KillBridge"
Filename: "{app}\android\adb.exe"; Parameters: "kill-server"; Flags: runhidden skipifdoesntexist; RunOnceId: "KillAdb"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel AirPlay"""; Flags: runhidden; RunOnceId: "DelFirewall"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\airplay-bridge.exe"""; Flags: runhidden; RunOnceId: "DelFirewallProg"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\android\adb.exe"""; Flags: runhidden; RunOnceId: "DelFirewallAdb"

[Messages]
en.FinishedLabel=iPhoneSpiegel is installed.%n%nHow to connect your iPhone:%n1. iPhone and PC on the same Wi-Fi/home network.%n2. On the iPhone: Control Center → Screen Mirroring → iPhoneSpiegel.%n3. Enter the PIN shown in the app window.%n%nImportant: the PC's network must be set to "Private" in Windows.
de.FinishedLabel=iPhoneSpiegel ist installiert.%n%nSo verbindest du dein iPhone:%n1. iPhone und PC im selben WLAN/Heimnetz.%n2. Am iPhone: Kontrollzentrum → Bildschirmsynchronisierung → iPhoneSpiegel.%n3. Die PIN aus dem App-Fenster eingeben.%n%nWichtig: Das Netzwerk am PC muss in Windows als „Privat“ eingestellt sein.

[Code]
// Sprache des Setups für die App merken (die App liest {app}\sprache.txt, solange im Menü „Automatisch“ gewählt ist)
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SaveStringToFile(ExpandConstant('{app}\sprache.txt'), ActiveLanguage, False);
end;

// Vor dem Installieren laufende App und AirPlay-Dienst beenden (z. B. beim Update)
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im iPhoneSpiegel.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im airplay-bridge.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  // ADB-Dienst der App beenden, sonst kann adb.exe nicht ersetzt werden
  if FileExists(ExpandConstant('{app}\android\adb.exe')) then
    Exec(ExpandConstant('{app}\android\adb.exe'), 'kill-server', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(300);
  Result := '';
end;
