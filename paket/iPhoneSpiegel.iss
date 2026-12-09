; Installer für iPhoneSpiegel (Inno Setup 6)
; Wird von paket-bauen.bat aufgerufen. Ergebnis: paket\Ausgabe\iPhoneSpiegel-Setup-1.0.0.exe

#define AppName "iPhoneSpiegel"
#define AppVersion "1.0.0"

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

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "Verknüpfung auf dem Desktop anlegen"; GroupDescription: "Zusätzlich:"

[Files]
Source: "dist\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\iPhoneSpiegel.exe"
Name: "{group}\{#AppName} deinstallieren"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\iPhoneSpiegel.exe"; Tasks: desktopicon

[Run]
; Firewall: AirPlay-Empfang nur im privaten Heimnetz erlauben (nicht in öffentlichen Netzen)
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel AirPlay"""; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""iPhoneSpiegel AirPlay"" dir=in action=allow program=""{app}\airplay-bridge.exe"" enable=yes profile=private"; Flags: runhidden
Filename: "{app}\iPhoneSpiegel.exe"; Description: "iPhoneSpiegel jetzt starten"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im airplay-bridge.exe"; Flags: runhidden; RunOnceId: "KillBridge"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""iPhoneSpiegel AirPlay"""; Flags: runhidden; RunOnceId: "DelFirewall"

[Messages]
de.FinishedLabel=iPhoneSpiegel ist installiert.%n%nSo verbindest du dein iPhone:%n1. iPhone und PC im selben WLAN/Heimnetz.%n2. Am iPhone: Kontrollzentrum → Bildschirmsynchronisierung → iPhoneSpiegel.%n3. Die PIN aus dem App-Fenster eingeben.%n%nWichtig: Das Netzwerk am PC muss in Windows als „Privat“ eingestellt sein.
