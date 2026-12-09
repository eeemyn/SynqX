# iPhoneSpiegel

Eigene Windows-App, die das iPhone auf den PC spiegelt (WLAN per AirPlay, später USB). Geschrieben in Rust.
Plan und Notizen: Obsidian-Vault `A:\Airplay\Airplay` → `01 Projekte/iPhone-Spiegel-App/`.

## Stand
**Phase 4 – erste echte Spiegelung (WLAN/AirPlay):** Bild über die Grafikkarte, Ton, Modell-Erkennung
(Dynamic Island / Notch / Home-Button), automatisches Drehen, Lautstärke vom iPhone, PIN-Kopplung.

## Starten
1. Einmalig `bridge\bauen.bat` (baut den AirPlay-Dienst mit MSYS2, ca. 2–5 Minuten).
2. `starten.bat` (beim ersten Mal wird kompiliert, ca. 1–2 Minuten).
3. Windows-Firewall fragt nach `airplay-bridge.exe`: nur **Private Netzwerke** erlauben.
4. iPhone: Kontrollzentrum → Bildschirmsynchronisierung → **iPhoneSpiegel**, PIN eingeben.

Einstellungen: Schieberegler-Symbol in der Leiste (Menü in der App) oder Rechtsklick aufs Tray-Symbol.
Gespeichert in `%APPDATA%\iPhoneSpiegel\einstellungen.txt`. Fensterposition und -größe werden gemerkt.
Protokolle: `%APPDATA%\iPhoneSpiegel\app.log` und `airplay.log`.

| Taste / Aktion | Wirkung |
|---|---|
| Handy ziehen | Fenster verschieben |
| Ecke unten rechts am Handy ziehen | Größe ändern |
| Leertaste | Pause |
| F11 oder Doppelklick aufs Handy | Vollbild, Esc beendet |
| Mausrad über Lautsprecher | Lautstärke, Klick = stumm |
| Pfeil unten in der Leiste | Leiste einklappen |
| Tray-Symbol: Klick / Rechtsklick | Fenster anzeigen / Menü (Anzeigen, Einstellungen, Beenden) |
| Esc bei offenem Menü | Menü schließen |

## Installer für Freunde
`paket\paket-bauen.bat` baut alles (Release) und erzeugt **eine** Datei:
`paket\Ausgabe\iPhoneSpiegel-Setup-1.0.0.exe`. Die installiert App, AirPlay-Dienst und alle DLLs,
legt die Firewall-Regel (nur private Netzwerke) an, Startmenü- und optional Desktop-Verknüpfung.
Quellcode (GPL) liegt als ZIP bei. Inno Setup wird bei Bedarf per winget installiert.

## Aufbau
- `crates/app` – Fenster, Oberfläche, Hauptschleife (Win32 + DirectComposition + Direct2D)
- `bridge/` – AirPlay-Dienst in C (UxPlay-Protokollkern), schickt Bild/Ton per Pipe an die App
- `crates/airplay` – startet den Dienst und liest seine Nachrichten
- `crates/usb` – USB-Spiegelung (Phase 5)
- `crates/decoder` – Hardware-Dekodierung (Media Foundation + D3D11-Videoprozessor)
- `crates/audio` – Ton (WASAPI) + Lautstärke

Lizenz: GPL-3.0 (wegen UxPlay-Code ab Phase 4).
