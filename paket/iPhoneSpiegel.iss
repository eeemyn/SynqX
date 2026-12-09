; Installer für iPhoneSpiegel (Inno Setup 6)
; Wird von paket-bauen.bat aufgerufen. Ergebnis: paket\Ausgabe\iPhoneSpiegel-Setup-1.2.0.exe

#define AppName "iPhoneSpiegel"
#define AppVersion "1.2.0"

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
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "Verknüpfung auf dem Desktop anlegen"; GroupDescription: "Zusätzlich:"

[InstallDelete]
; alte Programmdateien entfernen, damit keine veralteten DLLs liegen bleiben
Type: files; Name: "{app}\*.dll"

[Files]
Source: "dist\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\iPhoneSpiegel.exe"
Name: "{group}\{#AppName} deinstallieren"; Filename: "{uninstallexe}"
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
Filename: "{app}\iPhoneSpiegel.exe"; Description: "iPhoneSpiegel jetzt starten"; Flags: nowait postinstall skipifsilent
; automatisches Update aus der App (still): danach die App wieder starten
Filename: "{app}\iPhoneSpiegel.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im airplay-bridge.exe"; Flags: runhidden; RunOnceId: "KillBridge"
Filename: "{app}\android\adb.exe"; Parameters: "kill-server"; Flags: runhidden skipifdoesntexist; RunOnceId: "KillAdb"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel AirPlay"""; Flags: runhidden; RunOnceId: "DelFirewall"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\airplay-bridge.exe"""; Flags: runhidden; RunOnceId: "DelFirewallProg"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\android\adb.exe"""; Flags: runhidden; RunOnceId: "DelFirewallAdb"

[Messages]
de.FinishedLabel=iPhoneSpiegel ist installiert.%n%nSo verbindest du dein iPhone:%n1. iPhone und PC im selben WLAN/Heimnetz.%n2. Am iPhone: Kontrollzentrum → Bildschirmsynchronisierung → iPhoneSpiegel.%n3. Die PIN aus dem App-Fenster eingeben.%n%nWichtig: Das Netzwerk am PC muss in Windows als „Privat“ eingestellt sein.

[Code]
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
