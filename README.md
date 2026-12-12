<p align="center">
  <img src="docs/logo.png" width="128" alt="SynqX logo">
</p>

<h1 align="center">SynqX</h1>

<p align="center">
  <b>Mirror your iPhone and Android screen to your Windows PC – smooth, with sound, inside a realistic device frame.</b>
</p>

<p align="center">
  <a href="https://github.com/eeemyn/SynqX/releases/latest"><img src="https://img.shields.io/github/v/release/eeemyn/SynqX?label=download&color=7c3aed" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4" alt="Windows 10 | 11">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="GPL-3.0"></a>
  <img src="https://img.shields.io/badge/made%20with-Rust-dea584" alt="Rust">
</p>

<p align="center">
  <a href="#english">English</a> · <a href="#deutsch">Deutsch</a>
</p>

<p align="center">
  <img src="docs/bilder/demo.gif" width="300" alt="SynqX demo: waiting screen, settings, mini mode">
</p>

<p align="center">
  <img src="docs/bilder/start.png" width="19%" alt="Waiting screen">
  <img src="docs/bilder/einstellungen.png" width="19%" alt="Settings">
  <img src="docs/bilder/tastenkuerzel.png" width="19%" alt="Shortcuts">
  <img src="docs/bilder/android-koppeln.png" width="19%" alt="Pair Android">
  <img src="docs/bilder/tooltip.png" width="19%" alt="Sidebar with tooltip">
</p>

---

<a id="english"></a>
## English

SynqX (formerly *iPhoneSpiegel*) is a free, open-source screen mirroring app for Windows 10/11.
Tap **Screen Mirroring** on your iPhone, or plug in your Android phone, and your screen appears in a
floating window that looks exactly like your phone. View only – no remote control.

### Features
- **Low latency** – hardware decoding on the GPU (Media Foundation + Direct3D 11), up to 120 fps,
  optional smoothing against Wi-Fi jitter, H.264 or H.265.
- **Sound** with volume control; the iPhone's volume buttons work too. The audio buffer adapts
  automatically to unstable Wi-Fi.
- **Exact frame for every iPhone** from iPhone 8 to iPhone 18 Pro Max (including the foldable iPhone Duo),
  with the real notch / Dynamic Island size and selectable case color.
- **Rotates automatically** with your phone; photos and videos fill the window.
- **Android via USB or Wi-Fi** – plug in the phone or pair once with a QR code. Picture and, from
  Android 11, sound.
- **iPhone via USB cable** – with Personal Hotspot, AirPlay runs over the cable instead of Wi-Fi.
- **Secure by default** – PIN on first connection, paired devices are remembered, only works in private networks.
- **Polished, minimal UI** in an Apple-like style with smooth spring animations, full screen, pause,
  tray icon and keyboard shortcuts.
- **Mini mode** – a small borderless window in a corner that shows only the picture, e.g. for a video on the side
  (Ctrl + M, shortcut adjustable).
- **Easy start** – a short setup guide on first start checks the network and firewall for you; one click creates an
  **error report** (ZIP) you can send if something goes wrong.
- **Automatic updates** with one click. English and German.

### Installation
1. Download `SynqX-Setup-x.y.z.exe` from the [**latest release**](https://github.com/eeemyn/SynqX/releases/latest) and run it.
   Each release lists the SHA256 checksum – check it with `Get-FileHash .\SynqX-Setup-x.y.z.exe` in PowerShell.
2. Put your phone and PC on the same home network. In Windows the network must be set to **Private**.
3. **iPhone:** Control Center → **Screen Mirroring** → **SynqX** → enter the PIN shown in the app window.

> [!NOTE]
> **“Windows protected your PC” / “Unknown publisher”?** That is expected. SynqX is a free hobby project and the
> setup is not signed with a paid code-signing certificate, so Microsoft Defender SmartScreen does not know it yet.
> Click **More info** → **Run anyway**. Only download the setup from this repository's
> [Releases](https://github.com/eeemyn/SynqX/releases/latest) page – the complete source code is public here.
>
> <img src="docs/bilder/smartscreen-en.png" width="600" alt="SmartScreen: click More info, then Run anyway">

<details>
<summary><b>iPhone via USB cable</b></summary>

1. Install **Apple Devices** (Microsoft Store) or iTunes for the USB driver.
2. iPhone: Settings → **Personal Hotspot** → turn on "Allow Others to Join", then plug in the cable.
3. Set the new "iPhone" network to **Private** in Windows and connect via Screen Mirroring as usual.
4. Since iOS 27 the iPhone sends only H.265 over the cable. Windows needs the **HEVC Video Extensions**
   (Microsoft Store) for that; SynqX then switches to H.265 by itself.
</details>

<details>
<summary><b>Android</b></summary>

1. Enable Developer options: Settings → About phone → tap **Build number** 7 times.
2. Settings → System → Developer options → turn on **USB debugging**.
3. Plug in the phone and confirm **"Allow USB debugging"**. The screen appears automatically.

**Wireless (Android 11+):** in SynqX open Settings → **Pair Android wirelessly**. On the phone:
Developer options → **Wireless debugging** → "Pair device with QR code" → scan the code in the app window.
</details>

### Controls
| Action | Result |
|---|---|
| Drag the phone | Move the window |
| Drag an edge or corner | Resize (keeps the shape) |
| Ctrl + mouse wheel | Bigger / smaller |
| Ctrl + F | Fit to screen (as big as possible) |
| Ctrl + 0 | Reset window size |
| Ctrl + , | Settings |
| Ctrl + M | Mini mode on / off (double-click or Esc to return) |
| Space | Pause |
| M | Mute / unmute |
| F11 or double-click | Full screen (Esc to exit) |
| Mouse wheel over the speaker icon | Volume |

### Troubleshooting
- **The iPhone doesn't find SynqX:** set the Windows network profile to **Private**
  (Settings → Network & Internet → your network). Phone and PC must be on the same network.
- **Stuttering picture or sound:** use 5 GHz Wi-Fi or a USB cable.
- **Something else?** Settings → Help → **Create error report …** saves a ZIP on your desktop. Please attach it to a
  [bug report](https://github.com/eeemyn/SynqX/issues/new/choose). Logs are in `%APPDATA%\SynqX`.

### Building from source
Requirements: Windows 10/11 (x64), [Rust](https://rustup.rs), [MSYS2](https://www.msys2.org) in `C:\msys64`
and the [UxPlay sources](https://github.com/FDH2/UxPlay) in `C:\msys64\home\<user>\UxPlay`
(the commit used for releases is in `bridge/uxplay-commit.txt`).

```bat
REM 1. Build the AirPlay service (C, UxPlay protocol core) with MSYS2 UCRT64
bridge\bauen.bat
REM 2. Build and run the app (downloads adb + scrcpy-server on first run)
starten.bat
REM 3. Optional: build the installer (Inno Setup)
paket\paket-bauen.bat
```

| Part | Purpose |
|---|---|
| `bridge/` | `airplay-bridge.exe`: AirPlay receiver based on UxPlay, sends video, audio and events to the app |
| `crates/app` | Window, UI, device models, main loop (Win32, DirectComposition, Direct2D) |
| `crates/airplay` | Starts the AirPlay service and reads its messages |
| `crates/android` | Android mirroring via adb and scrcpy-server |
| `crates/decoder` | Hardware video decoding (Media Foundation, D3D11 video processor) |
| `crates/audio` | Audio output via WASAPI |
| `paket/` | Installer (Inno Setup) |
| `.github/workflows/build.yml` | Builds the installer on GitHub Actions (same script), attaches it with its SHA256 checksum to a draft release |

### Credits
SynqX stands on the shoulders of these projects:
- [**UxPlay**](https://github.com/FDH2/UxPlay) by F. Duncanh and contributors – the AirPlay protocol core (GPL-3.0),
  based on [RPiPlay](https://github.com/FD-/RPiPlay) and [shairplay](https://github.com/juhovh/shairplay)
- [**scrcpy**](https://github.com/Genymobile/scrcpy) by Genymobile / Romain Vimont (Apache-2.0) – Android screen and audio capture
- [**Android SDK Platform-Tools**](https://developer.android.com/tools/releases/platform-tools) – `adb`
- [**FFmpeg**](https://ffmpeg.org) (LGPL-2.1) – audio decoding (AAC-ELD, AAC, ALAC), slim static build via `bridge/ffmpeg-mini.sh`
- mDNS part of UxPlay (kgbook, LGPL-2.1) – adapted copy in `bridge/mdnsd`
- [**OpenSSL**](https://www.openssl.org), [llhttp](https://github.com/nodejs/llhttp), [windows-rs](https://github.com/microsoft/windows-rs),
  [MSYS2](https://www.msys2.org) and [Inno Setup](https://jrsoftware.org/isinfo.php)

Developed by [Emin](https://github.com/eeemyn) together with [Claude](https://claude.ai) by
[Anthropic](https://www.anthropic.com) (Claude Code).

### License
[GPL-3.0-or-later](LICENSE), because the AirPlay part is based on UxPlay (GPL-3.0). The installer
includes the complete source code.

AirPlay and iPhone are trademarks of Apple Inc. Android is a trademark of Google LLC.
This project is not affiliated with Apple or Google.

---

<a id="deutsch"></a>
## Deutsch

SynqX (früher *iPhoneSpiegel*) ist eine kostenlose Open-Source-App für Windows 10/11, die den Bildschirm
deines iPhones oder Android-Handys auf den PC spiegelt. Am iPhone **Bildschirmsynchronisierung** antippen
oder das Android-Handy anstecken – das Bild erscheint in einem schwebenden Fenster, das genau wie dein
Handy aussieht. Nur anzeigen, keine Fernsteuerung.

### Funktionen
- **Geringe Verzögerung:** Dekodierung auf der Grafikkarte, bis 120 Bilder/s, optionale Glättung gegen
  WLAN-Schwankungen, H.264 oder H.265.
- **Ton** mit Lautstärkeregler, die Lautstärketasten des iPhones steuern mit. Der Ton-Puffer passt sich
  automatisch an wackliges WLAN an.
- **Exakter Rahmen für jedes iPhone** ab iPhone 8 bis iPhone 18 Pro Max (auch das faltbare iPhone Duo),
  mit echter Notch/Dynamic Island und wählbarer Gehäusefarbe.
- **Dreht automatisch** mit; Fotos und Videos werden formatfüllend gezeigt.
- **Android per USB oder WLAN:** einstecken oder einmal per QR-Code koppeln. Bild und ab Android 11 auch Ton.
- **iPhone per USB-Kabel:** mit persönlichem Hotspot läuft AirPlay über das Kabel statt übers WLAN.
- **Sicher:** PIN beim ersten Verbinden, gekoppelte Geräte werden gemerkt, nur in privaten Netzwerken.
- **Schlichte Oberfläche im Apple-Stil** mit weichen Animationen, Vollbild, Pause, Tray-Symbol und Tastenkürzeln.
- **Mini-Modus:** kleines randloses Fenster in einer Ecke, das nur das Bild zeigt, z. B. für ein Video nebenbei
  (Strg + M, Kürzel änderbar).
- **Einfacher Start:** Eine kurze Einrichtungshilfe prüft beim ersten Start Netzwerk und Firewall; per Klick entsteht
  ein **Fehlerbericht** (ZIP), den man bei Problemen schicken kann.
- **Automatische Updates** per Klick. Deutsch und Englisch.

### Installieren
1. Unter [**Releases**](https://github.com/eeemyn/SynqX/releases/latest) `SynqX-Setup-x.y.z.exe` herunterladen und starten.
   Jedes Release nennt die SHA256-Prüfsumme – prüfen mit `Get-FileHash .\SynqX-Setup-x.y.z.exe` in PowerShell.
2. Handy und PC ins selbe Heimnetz. Das Netzwerk muss in Windows auf **Privat** stehen.
3. **iPhone:** Kontrollzentrum → **Bildschirmsynchronisierung** → **SynqX** → PIN aus dem App-Fenster eingeben.

> [!NOTE]
> **„Der Computer wurde durch Windows geschützt“ / „Unbekannter Herausgeber“?** Das ist normal. SynqX ist ein
> kostenloses Hobbyprojekt, das Setup ist nicht mit einem kostenpflichtigen Code-Signing-Zertifikat signiert,
> deshalb kennt Microsoft Defender SmartScreen es noch nicht. Auf **Weitere Informationen** → **Trotzdem ausführen**
> klicken. Das Setup nur über die [Releases](https://github.com/eeemyn/SynqX/releases/latest) dieses Repos
> herunterladen – der komplette Quellcode ist hier öffentlich.
>
> <img src="docs/bilder/smartscreen-de.png" width="600" alt="SmartScreen: Weitere Informationen, dann Trotzdem ausführen">

<details>
<summary><b>iPhone per USB-Kabel</b></summary>

1. Am PC **„Apple-Geräte“** (Microsoft Store) oder iTunes installieren (USB-Treiber).
2. iPhone: Einstellungen → **Persönlicher Hotspot** → „Zugriff für andere erlauben“ an, Kabel anstecken.
3. Das neue Netzwerk „iPhone“ in Windows auf **Privat** stellen und wie gewohnt verbinden.
4. Seit iOS 27 schickt das iPhone übers Kabel nur H.265. Dafür braucht Windows die **HEVC-Videoerweiterung**
   (Microsoft Store); SynqX stellt dann selbst auf H.265 um.
</details>

<details>
<summary><b>Android</b></summary>

1. Entwickleroptionen freischalten: Einstellungen → Über das Telefon → 7× auf **Build-Nummer** tippen.
2. Einstellungen → System → Entwickleroptionen → **USB-Debugging** einschalten.
3. Handy anstecken und **„USB-Debugging zulassen“** bestätigen. Das Bild erscheint von selbst.

**Kabellos (ab Android 11):** in SynqX Einstellungen → **Android kabellos koppeln**. Am Handy:
Entwickleroptionen → **Kabelloses Debugging** → „Gerät über QR-Code koppeln“ → Code im App-Fenster scannen.
</details>

### Bedienung
| Aktion | Wirkung |
|---|---|
| Handy ziehen | Fenster verschieben |
| Kante oder Ecke ziehen | Größe ändern (Form bleibt erhalten) |
| Strg + Mausrad | größer / kleiner |
| Strg + F | An Bildschirm anpassen (so groß wie möglich) |
| Strg + 0 | Fenstergröße zurücksetzen |
| Strg + , | Einstellungen |
| Strg + M | Mini-Modus an / aus (zurück per Doppelklick oder Esc) |
| Leertaste | Pause |
| M | Ton an / aus |
| F11 oder Doppelklick | Vollbild (Esc beendet) |
| Mausrad über dem Lautsprecher-Symbol | Lautstärke |

### Hilfe bei Problemen
- **Das iPhone findet SynqX nicht:** In Windows das Netzwerkprofil auf **Privat** stellen
  (Einstellungen → Netzwerk und Internet → dein Netzwerk). Handy und PC müssen im selben Netz sein.
- **Bild oder Ton ruckelt:** 5-GHz-WLAN oder USB-Kabel nutzen.
- **Etwas anderes?** Einstellungen → Hilfe → **Fehlerbericht erstellen …** legt eine ZIP auf den Desktop. Bitte an eine
  [Fehlermeldung](https://github.com/eeemyn/SynqX/issues/new/choose) anhängen. Protokolle liegen in `%APPDATA%\SynqX`.

Selbst bauen, Aufbau, Danksagungen und Lizenz: siehe den [englischen Teil](#english) oben.
