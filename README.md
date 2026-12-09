# iPhoneSpiegel

**Das iPhone-Display live auf dem Windows-PC – flüssig, mit Ton und im passenden iPhone-Rahmen.**

*Deutsch · [English](#english)*

iPhoneSpiegel ist ein kostenloser AirPlay-Empfänger für Windows 10/11. Am iPhone einfach
*Bildschirmsynchronisierung* antippen, und das Bild erscheint in einem schwebenden Fenster, das
genau wie dein iPhone aussieht. Nur anzeigen, keine Fernsteuerung – geschrieben in Rust, das
AirPlay-Protokoll kommt von [UxPlay](https://github.com/FDH2/UxPlay).

<p align="center">
  <img src="docs/bilder/start.png" width="19%" alt="Wartebildschirm">
  <img src="docs/bilder/einstellungen.png" width="19%" alt="Einstellungen">
  <img src="docs/bilder/tastenkuerzel.png" width="19%" alt="Tastenkürzel">
  <img src="docs/bilder/android-koppeln.png" width="19%" alt="Android kabellos koppeln">
  <img src="docs/bilder/tooltip.png" width="19%" alt="Seitenleiste mit Hinweis">
</p>
<p align="center"><sub>Wartebildschirm · Einstellungen · Tastenkürzel · Android kabellos koppeln · Seitenleiste</sub></p>

## Funktionen
- **Geringe Verzögerung:** Dekodierung auf der Grafikkarte (Media Foundation + D3D11), Anzeige ohne Umweg
  über DirectComposition, bis 120 Bilder/s. Optionale Glättung gegen WLAN-Schwankungen.
  Wahlweise H.264 oder H.265 (schärfer, braucht die HEVC-Videoerweiterung von Microsoft).
- **Ton** mit Lautstärkeregler; die Lautstärketasten des iPhones steuern mit.
- **Exakter Rahmen für jedes iPhone** ab iPhone 8 bis iPhone 18 Pro Max, inklusive des faltbaren
  iPhone Duo (zu- und aufgeklappt). Gehäusefarbe im Menü wählbar.
- **Dreht automatisch** mit, wenn du das iPhone drehst; Fotos und Videos werden formatfüllend gezeigt.
- **iPhone per USB-Kabel** (Test): Persönlichen Hotspot einschalten und Kabel anstecken, dann läuft
  AirPlay über das Kabel statt übers WLAN. Die USB-Verbindung hat automatisch Vorrang.
- **Sicher:** PIN beim ersten Verbinden, gekoppelte iPhones werden gemerkt, Empfang nur in privaten Netzwerken.
- Vollbild, Pause, Tray-Symbol, Fenstergröße frei ziehbar, alles merkt sich die App.
- **Deutsch und Englisch:** Die Sprache kommt automatisch aus dem Setup bzw. der Windows-Sprache und lässt
  sich in den Einstellungen umstellen.
- Kein Standby während des Spiegelns; Hinweis, wenn das Netzwerk auf „Öffentlich“ steht.
- **Android per USB oder WLAN** (neu, Test): Android-Handy einstecken oder einmal per QR-Code
  koppeln, es erscheint automatisch – mit Bild und ab Android 11 auch Ton. Nur Spiegeln, keine
  Steuerung vom PC aus.

## Installieren
1. Unter [**Releases**](https://github.com/eeemyn/iPhoneSpiegel/releases) die Datei
   `iPhoneSpiegel-Setup-x.y.z.exe` herunterladen und starten.
2. iPhone und PC ins selbe Heimnetz. Das Netzwerk muss in Windows auf **Privat** stehen.
3. iPhone: Kontrollzentrum → **Bildschirmsynchronisierung** → **iPhoneSpiegel** → PIN aus dem App-Fenster eingeben.

### iPhone per USB-Kabel
1. Am PC die App **„Apple-Geräte“** (Microsoft Store) oder iTunes installieren (bringt den USB-Treiber mit).
2. iPhone: Einstellungen → **Persönlicher Hotspot** → „Zugriff für andere erlauben“ an, Kabel anstecken.
3. Windows: das neue Netzwerk („iPhone“) auf **Privat** stellen. Dann wie gewohnt über die
   Bildschirmsynchronisierung verbinden – die App antwortet jetzt über das Kabel.

### Android-Handy
1. Am Handy einmalig die **Entwickleroptionen** freischalten: Einstellungen → Über das Telefon →
   7× auf **Build-Nummer** tippen.
2. Einstellungen → System → Entwickleroptionen → **USB-Debugging** einschalten.
3. Handy per USB-Kabel anstecken und am Handy **„USB-Debugging zulassen“** bestätigen
   (Haken bei „Immer von diesem Computer zulassen“). Das Bild erscheint dann von selbst.

**Kabellos (ab Android 11):** In der App Einstellungen → **Android kabellos koppeln (QR-Code)**.
Am Handy: Entwickleroptionen → **Kabelloses Debugging** einschalten → „Gerät über QR-Code koppeln“ →
QR-Code aus dem App-Fenster scannen. Danach verbindet sich das Handy im selben WLAN von selbst,
solange „Kabelloses Debugging“ an ist.

## Bedienung
| Aktion | Wirkung |
|---|---|
| Handy ziehen | Fenster verschieben |
| Kante oder Ecke des Handys ziehen | Größe ändern (Form bleibt erhalten) |
| Strg + Mausrad über dem Handy | größer / kleiner |
| Strg + 0 | Fenstergröße zurücksetzen (auch in den Einstellungen) |
| Strg + , | Einstellungen |
| M | Ton an / aus |
| Leertaste | Pause |
| F11 oder Doppelklick aufs Handy | Vollbild, Esc beendet |
| Mausrad über dem Lautsprecher-Symbol | Lautstärke, Klick = stumm |
| Schieberegler-Symbol | Einstellungen (Name, Auflösung, Bildrate, Glättung, Drehrichtung, Gehäusefarbe, PIN, Sprache) |
| Tray-Symbol: Klick / Rechtsklick | Fenster anzeigen / Menü |

Einstellungen und Protokolle liegen in `%APPDATA%\iPhoneSpiegel`.

## Updates
Die App schaut beim Start hier auf GitHub nach einer neueren Version. Gibt es eine, erscheint auf dem
Warte-Bildschirm der Knopf **„Update auf x.y.z installieren“**: ein Klick lädt das Setup, ersetzt die alte
Version und startet die App neu. Einstellungen und gekoppelte iPhones bleiben erhalten.
Abschalten: Einstellungen → „Nach Updates suchen“ → Aus. Ein neues Setup lässt sich auch einfach über die
alte Version installieren.

## Selbst bauen
Voraussetzungen: Windows 10/11 (x64), [Rust](https://rustup.rs), [MSYS2](https://www.msys2.org) in `C:\msys64`
und die [UxPlay-Quellen](https://github.com/FDH2/UxPlay) unter `C:\msys64\home\<Benutzer>\UxPlay`.

```bat
REM 1. AirPlay-Dienst (C, UxPlay-Protokollkern) mit MSYS2 UCRT64 bauen
bridge\bauen.bat
REM 2. App bauen und starten (lädt beim ersten Mal adb + scrcpy-Server nach android\)
starten.bat
REM 3. Optional: Installer bauen (Inno Setup wird bei Bedarf per winget installiert)
paket\paket-bauen.bat
```

### Aufbau
| Teil | Aufgabe |
|---|---|
| `bridge/` | `airplay-bridge.exe`: AirPlay-Empfang mit dem Protokollteil von UxPlay, schickt Bild, Ton und Ereignisse per Pipe an die App |
| `crates/app` | Fenster, Oberfläche, iPhone-Modelle, Hauptschleife (Win32, DirectComposition, Direct2D) |
| `crates/airplay` | startet den Dienst und liest seine Nachrichten |
| `crates/decoder` | H.264-Dekodierung auf der Grafikkarte (Media Foundation, D3D11-Videoprozessor) |
| `crates/audio` | Tonausgabe über WASAPI |
| `paket/` | Installer (Inno Setup), sammelt alle benötigten DLLs |

## Danke
iPhoneSpiegel steht auf den Schultern dieser Projekte:
- [**UxPlay**](https://github.com/FDH2/UxPlay) von F. Duncanh und Mitwirkenden – der AirPlay-Protokollkern
  (GPL-3.0), ohne den es diese App nicht gäbe. UxPlay baut auf
  [RPiPlay](https://github.com/FD-/RPiPlay) und [shairplay](https://github.com/juhovh/shairplay) auf.
- [**scrcpy**](https://github.com/Genymobile/scrcpy) von Genymobile/Romain Vimont (Apache-2.0) –
  der Server auf dem Android-Handy, der Bild und Ton schickt
- [**Android SDK Platform-Tools**](https://developer.android.com/tools/releases/platform-tools) – `adb`
- [**FFmpeg**](https://ffmpeg.org) (LGPL-2.1) – Ton-Dekodierung (AAC-ELD, AAC, ALAC); als schlanke Version
  mit nur diesen Decodern fest eingebaut (`bridge/ffmpeg-mini.sh`, Quelle: Tag `n7.1.1` auf GitHub)
- mDNS-Teil von UxPlay (kgbook, LGPL-2.1) – als angepasste Kopie in `bridge/mdnsd` (alle Netzwerkkarten, USB zuerst)
- [**OpenSSL**](https://www.openssl.org) und [llhttp](https://github.com/nodejs/llhttp) – über UxPlay
- [**windows-rs**](https://github.com/microsoft/windows-rs) – Rust-Zugriff auf die Windows-APIs
- [**MSYS2**](https://www.msys2.org) – Werkzeuge zum Bauen des AirPlay-Dienstes
- [**Inno Setup**](https://jrsoftware.org/isinfo.php) – Installer

Entwickelt von [Emin](https://github.com/eeemyn) zusammen mit [Claude](https://claude.ai) von
[Anthropic](https://www.anthropic.com) (Claude Code), das große Teile des Codes geschrieben hat.

## Rechtliches
Lizenz: [GPL-3.0-or-later](LICENSE), weil der AirPlay-Teil auf UxPlay (GPL-3.0) basiert.
Der Installer enthält den vollständigen Quellcode als ZIP.

AirPlay und iPhone sind Marken von Apple Inc., Android ist eine Marke von Google LLC.
Dieses Projekt steht in keiner Verbindung zu Apple oder Google.

---

<a id="english"></a>
## English

**Your iPhone screen live on your Windows PC – smooth, with sound, inside a matching iPhone frame.**

iPhoneSpiegel ("iPhone mirror") is a free AirPlay receiver for Windows 10/11. Tap *Screen Mirroring*
on your iPhone and the picture appears in a floating window that looks exactly like your iPhone.
View only, no remote control. Written in Rust; the AirPlay protocol comes from
[UxPlay](https://github.com/FDH2/UxPlay).

<p align="center">
  <img src="docs/bilder/start.png" width="19%" alt="Waiting screen">
  <img src="docs/bilder/einstellungen.png" width="19%" alt="Settings">
  <img src="docs/bilder/tastenkuerzel.png" width="19%" alt="Shortcuts">
  <img src="docs/bilder/android-koppeln.png" width="19%" alt="Pair Android">
  <img src="docs/bilder/tooltip.png" width="19%" alt="Sidebar with tooltip">
</p>
<p align="center"><sub>Waiting screen · Settings · Shortcuts · Pair Android wirelessly · Sidebar</sub></p>

### Features
- **Low latency:** hardware decoding on the GPU (Media Foundation + D3D11), up to 120 fps, optional
  smoothing against Wi-Fi jitter, H.264 or H.265 (sharper, needs Microsoft's HEVC Video Extensions).
- **Sound** with volume control; the iPhone's volume buttons work too.
- **Exact frame for every iPhone** from iPhone 8 to iPhone 18 Pro Max, including the foldable iPhone Duo,
  with the real notch / Dynamic Island size. Case color selectable in the menu.
- **Rotates automatically** with your iPhone; photos and videos fill the window.
- **iPhone via USB cable** (beta): turn on Personal Hotspot and plug in the cable – AirPlay then runs over
  the cable instead of Wi-Fi, USB is preferred automatically.
- **Android via USB or Wi-Fi** (beta): plug in the phone or pair once with a QR code. Picture and, from
  Android 11, sound. Mirroring only.
- **Secure:** PIN on first connection, paired iPhones are remembered, private networks only.
- Full screen, pause, tray icon, freely resizable window, no standby while mirroring.
- **German and English:** the language is taken from the installer / Windows language and can be changed
  in the settings.

### Install
1. Download `iPhoneSpiegel-Setup-x.y.z.exe` from [**Releases**](https://github.com/eeemyn/iPhoneSpiegel/releases) and run it.
2. Put iPhone and PC on the same home network. The network must be set to **Private** in Windows.
3. iPhone: Control Center → **Screen Mirroring** → **iPhoneSpiegel** → enter the PIN shown in the app window.

**iPhone via USB:** install **Apple Devices** (Microsoft Store) or iTunes for the USB driver, turn on
Settings → **Personal Hotspot** → "Allow Others to Join", plug in the cable, set the new "iPhone" network
to **Private** in Windows, then connect via Screen Mirroring as usual.

**Android:** enable Developer options (Settings → About phone → tap **Build number** 7 times), turn on
**USB debugging**, plug in the phone and confirm "Allow USB debugging". For wireless (Android 11+):
app settings → **Pair Android wirelessly** → on the phone: Developer options → **Wireless debugging** →
"Pair device with QR code" → scan the code in the app window.

### Controls
| Action | Result |
|---|---|
| Drag the phone | Move window |
| Drag an edge or corner | Resize (keeps the shape) |
| Ctrl + mouse wheel | Bigger / smaller |
| Ctrl + 0 | Reset window size (also in the settings) |
| Ctrl + , | Settings |
| M | Mute / unmute |
| Space | Pause |
| F11 or double-click | Full screen, Esc to exit |
| Mouse wheel over the speaker icon | Volume, click = mute |
| Slider icon | Settings (name, resolution, frame rate, smoothing, rotation, case color, PIN, language) |
| Tray icon: click / right-click | Show window / menu |

Settings and logs are stored in `%APPDATA%\iPhoneSpiegel`. The app checks GitHub for new versions on
start and installs them with one click (can be turned off in the settings).

### Credits & legal
Built on [UxPlay](https://github.com/FDH2/UxPlay), [scrcpy](https://github.com/Genymobile/scrcpy),
Android platform-tools, FFmpeg, OpenSSL, llhttp, windows-rs, MSYS2 and Inno Setup (see the German
"Danke" section above). Developed by [Emin](https://github.com/eeemyn) together with
[Claude](https://claude.ai) by [Anthropic](https://www.anthropic.com).

License: [GPL-3.0-or-later](LICENSE). AirPlay and iPhone are trademarks of Apple Inc., Android is a
trademark of Google LLC. This project is not affiliated with Apple or Google.
