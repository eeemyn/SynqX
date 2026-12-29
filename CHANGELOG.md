# Changelog / Änderungen

## 2.2.0
**English**
- **Sharper picture in the window.** Shrinking the device's picture to the window cost fine lines and text up to half of their
  contrast. Now most of it stays, with less flicker on fine patterns (measured on Windows: 82 instead of 48 percent for
  the finest strokes). The Linux version got the same treatment and needs much less computing power for it.
- **Every device in the resolution it really has.** SynqX knows the screen of each iPhone, iPad and iPhone Duo and asks for
  exactly that instead of one size for all. Landscape pictures of iPhones are larger, too.
- **Android in full resolution.** With H.265, phones send up to 3200 pixels over the cable and up to 2560 over Wi-Fi instead of
  2160. If the phone or the PC cannot handle H.265, SynqX carries on with H.264 by itself without disconnecting.
- **H.265 by itself where it helps.** "Auto" uses it when the graphics card decodes it (Linux: at least four processor
  cores). It looks better at the same data rate. H.264 can still be chosen.
- **Steadier frame rate over Wi-Fi.** The smoothing follows the real gaps of your network and catches up without
  skipping. In a simulated Wi-Fi with radio pauses, visible stutters fell from 25 to 1 per minute, for about 25 milliseconds
  more delay; in a good Wi-Fi it adds about 3 milliseconds.
- **SynqX and its AirPlay service get priority** while another program keeps the PC busy, and Windows no longer slows them
  down to save power.
- Error reports now contain the frames received and shown per second, the data rate, the longest gap and what the device
  itself reports, so the cause of a stutter can be found.
- **Device frames that look real.** The metal edge now reflects light like the real thing: satin aluminum, brushed
  titanium or polished steel, depending on the model. The glass has a rounded edge, buttons are curved, and antenna lines,
  earpiece and camera look like on the device. For every iPhone, iPad, the iPhone Duo and Android phones.
- **The light always comes from above,** also in landscape: reflections and shadow move along while the device turns.
- **Android phones get their own shape.** SynqX asks the phone for its corner radius and size (Android 12 or newer) and
  puts the buttons where they are on most phones, or on a Google Pixel.
- Drawing the frame takes less work while mirroring: it is calculated once and then only shown.
- **Clean edge between picture and frame.** The frame now lies on top of the picture and cuts it out smoothly, also while
  turning. With the menu open or paused, the darkened area now follows the corners of the screen exactly.
- **Smoother rotation.** The frame turns in one flowing movement, the old picture fades into the new one, and size and
  side bar glide along, also in full screen. Turn the device back halfway and the frame follows without a stop. Corners of
  an iPad no longer get cut off while turning.
- **New: rotation direction "Automatic"** (default). Android phones report whether they were turned left or right, even
  when flipped straight from one side to the other. iPhones and iPads do not report it, so SynqX reads it from the picture:
  right after a turn they still send the old picture tilted for about a tenth of a second. If that is not possible (a black
  screen, for example), SynqX uses the last direction, and iPads with the camera on the long side turn so that it is on
  top. In landscape the rotate button turns the frame to the other side. "Left" and "Right" can still be set permanently.
- **iPhone and iPad: the frame turns in step with the device.** SynqX follows the rotation animation inside the mirrored
  picture, so the content stays upright while the frame turns around it.
- **The picture comes back by itself.** If video data arrives but no picture appears, SynqX notices after about six
  seconds and starts over instead of showing a frozen picture. With Android this happens without any action.
- **The AirPlay service stays reachable.** Each mirroring session left connections open until the PC no longer accepted
  any; after a single network error the PC was still listed on the iPhone but could not be reached. Both are fixed, and
  so are three ways a faulty device could crash the service or slow down the PC.
- **A device set to silent no longer mutes SynqX for good.** The volume you chose is kept for the next start.
- **The picture keeps running** while the menu of the icon next to the clock is open (Windows).
- **Clicking an option that is already selected** no longer drops the connection.
- **Cable without hotspot restarts by itself** if its Windows service ever crashes.
- **Linux: the firewall ports are now right.** SynqX uses 7000–7100 as described in the guide; before, it used random
  ports, so an active firewall blocked it. The PC also no longer stays awake after a crash.
- Settings survive if the file was saved with a different text encoding, and a clock change on the PC no longer ends the
  connection.

**Deutsch**
- **Schärferes Bild im Fenster.** Beim Verkleinern auf Fenstergröße verloren feine Linien und Schrift bis zur Hälfte ihres
  Kontrasts. Jetzt bleibt das meiste erhalten, und feine Muster flimmern weniger (unter Windows gemessen: 82 statt 48 Prozent
  bei den feinsten Strichen). Die Linux-Version macht es genauso und braucht dafür deutlich weniger Rechenleistung.
- **Jedes Gerät in seiner echten Auflösung.** SynqX kennt den Bildschirm jedes iPhones, iPads und des iPhone Duo und fordert
  genau diese Größe an statt einer für alle. Auch Querformat-Bilder von iPhones sind größer.
- **Android in voller Auflösung.** Mit H.265 schicken Handys übers Kabel bis zu 3200 und im WLAN bis zu 2560 Bildpunkte statt
  2160. Schafft das Handy oder der PC kein H.265, geht es ohne Trennen von selbst mit H.264 weiter.
- **H.265 von selbst, wo es hilft.** „Auto“ nutzt es, wenn die Grafikkarte es dekodiert (Linux: ab vier Prozessorkernen).
  Bei gleicher Datenrate sieht es besser aus. H.264 lässt sich weiter fest einstellen.
- **Gleichmäßigere Bildrate im WLAN.** Die Glättung richtet sich nach den echten Lücken im Netz und holt auf, ohne zu
  springen. In einem simulierten WLAN mit Funkpausen sank die Zahl sichtbarer Ruckler von 25 auf 1 pro Minute, bei rund
  25 Millisekunden mehr Verzögerung; in gutem WLAN sind es etwa 3 Millisekunden.
- **SynqX und sein AirPlay-Dienst haben Vorrang,** wenn ein anderes Programm den PC auslastet, und Windows bremst sie nicht mehr
  zum Stromsparen.
- Der Fehlerbericht enthält jetzt empfangene und gezeigte Bilder je Sekunde, Datenrate, längste Lücke und die Angaben des
  Geräts selbst, damit sich die Ursache eines Rucklers finden lässt.
- **Geräterahmen, die echt aussehen.** Die Metallkante spiegelt Licht jetzt wie beim echten Gerät: seidenmattes
  Aluminium, gebürstetes Titan oder polierter Stahl, je nach Modell. Das Glas hat eine gerundete Kante, die Tasten sind
  gewölbt, Antennenstreifen, Hörer und Kamera sehen aus wie am Gerät. Für alle iPhones, iPads, das iPhone Duo und Android.
- **Das Licht kommt immer von oben,** auch im Querformat: Lichtreflexe und Schatten wandern beim Drehen mit.
- **Android-Handys bekommen ihre eigene Form.** SynqX fragt das Handy nach Eckradius und Größe (ab Android 12) und setzt
  die Tasten dorthin, wo sie bei den meisten Handys bzw. beim Google Pixel sitzen.
- Der Rahmen kostet beim Spiegeln weniger Rechenzeit: Er wird einmal berechnet und dann nur noch gezeigt.
- **Saubere Kante zwischen Bild und Rahmen.** Der Rahmen liegt jetzt über dem Bild und schneidet es glatt aus, auch
  während der Drehung. Bei offenem Menü und in der Pause passt die abgedunkelte Fläche genau in die Bildschirmecken.
- **Flüssigere Drehung.** Der Rahmen dreht sich in einer durchgehenden Bewegung, das alte Bild geht weich in das neue
  über, Größe und Seitenleiste gleiten mit, auch im Vollbild. Dreht man das Gerät auf halbem Weg zurück, folgt der Rahmen
  ohne Halt. Beim iPad werden während der Drehung keine Ecken mehr abgeschnitten.
- **Neu: Drehrichtung „Automatisch“** (Standard). Android-Handys melden, ob sie nach links oder rechts gedreht wurden, auch
  wenn man sie direkt von einer Seite auf die andere dreht. iPhones und iPads melden das nicht, darum liest SynqX es aus dem
  Bild: Direkt nach dem Drehen schicken sie für etwa eine Zehntelsekunde noch das alte Bild, zur Seite gekippt. Geht das
  nicht (z. B. bei schwarzem Bildschirm), nimmt SynqX die letzte Richtung, und iPads mit der Kamera auf der langen Seite
  drehen so, dass sie oben liegt. Quer dreht der Knopf „Drehen“ den Rahmen auf die andere Seite. „Links“ und „Rechts“
  gehen weiterhin fest.
- **iPhone und iPad: Der Rahmen dreht im Gleichschritt mit dem Gerät.** SynqX folgt der Drehanimation im gespiegelten
  Bild, der Inhalt bleibt dabei aufrecht, während sich der Rahmen darum dreht.
- **Das Bild kommt von selbst zurück.** Kommen Videodaten an, aber es erscheint kein Bild, merkt SynqX das nach rund
  sechs Sekunden und setzt neu an, statt ein stehendes Bild zu zeigen. Bei Android geschieht das ganz ohne Zutun.
- **Der AirPlay-Dienst bleibt erreichbar.** Jedes Spiegeln ließ Verbindungen offen, bis der PC keine mehr annahm; nach
  einem einzigen Netzwerkfehler stand der PC noch in der Liste am iPhone, war aber nicht mehr zu erreichen. Beides ist
  behoben, ebenso drei Wege, auf denen ein fehlerhaftes Gerät den Dienst abstürzen lassen oder den PC ausbremsen konnte.
- **Ein lautlos gestelltes Gerät macht SynqX nicht mehr dauerhaft stumm.** Die gewählte Lautstärke gilt beim nächsten
  Start wieder.
- **Das Bild läuft weiter,** während das Menü am Symbol neben der Uhr offen ist (Windows).
- **Ein Klick auf eine schon gewählte Einstellung** trennt die Verbindung nicht mehr.
- **Kabel ohne Hotspot startet von selbst neu,** falls der Windows-Dienst dafür einmal abstürzt.
- **Linux: Die Ports für die Firewall stimmen jetzt.** SynqX benutzt 7000–7100, wie es in der Anleitung steht; bisher
  waren es zufällige, und eine aktive Firewall blockierte sie. Nach einem Absturz bleibt der PC auch nicht mehr wach.
- Einstellungen bleiben erhalten, wenn die Datei in einer anderen Textkodierung gespeichert wurde, und eine Zeitumstellung
  am PC beendet die Verbindung nicht mehr.

## 2.1.0
**English**
- **The PIN now really protects.** Before, a manipulated device on the same network could skip the PIN and show its
  picture, try PINs without limit or make the AirPlay service crash. Now nothing is shown without the right PIN, and after
  five wrong ones the PC waits before accepting the next, longer each time. Devices you already paired stay paired.
- **"Forget paired devices" takes effect at once,** no longer only after a restart of the service.
- **Long PC names no longer hide the PC.** Names with many umlauts or emojis made SynqX disappear from the list on the
  iPhone; names with a dot showed up wrong. Both work now, and you can type emojis into the name field.
- **Two PCs with the same name** on one network: the second one calls itself "SynqX (2)". The waiting screen shows the
  name that is really in the list on the iPhone.
- **PCs with an external Hyper-V switch** are found by the iPhone and iPad.
- **New: settings without a mouse.** Ctrl + , opens them; Tab, arrow keys, Enter and Space do the rest, with a clear frame
  around the selected row (Windows).
- **New: help for the first connection.** If no device has ever connected, the waiting screen names the most common
  reasons after 45 seconds.
- **Sound stays in sync.** After a Wi-Fi hiccup the sound used to lag behind until you reconnected (0.15 seconds in our
  measurement). Now it catches up by itself within about two minutes, without gaps or audible changes. On devices that do
  not run at 44.1 kHz the Linux version no longer crackles.
- **Reconnecting right after a lost connection is faster.** If the iPhone disappeared (Wi-Fi gone, switch to the cable),
  the service could be blocked for more than three seconds. Now it is free again after 0.3 seconds.
- **The AirPlay service no longer crashes** when a device sends damaged video data or tries to pair while the PIN is off.
- **Declined the Windows prompt during an update?** SynqX stays open and offers the update again instead of disappearing.
- Leaving full screen, mini or presentation mode after unplugging a monitor no longer puts the window where nobody sees it.
- SynqX also starts on PCs without a usable graphics card (virtual machine, missing driver), only slower.
- If the AirPlay service cannot reopen its port, it restarts by itself instead of waiting for nothing.
- Error reports mask hardware addresses and your user name in paths. FFmpeg updated to 7.1.6 (security fixes).

**Deutsch**
- **Die PIN schützt jetzt wirklich.** Bisher konnte ein manipuliertes Gerät im selben Netz die PIN umgehen und sein Bild
  zeigen, beliebig oft raten oder den AirPlay-Dienst abstürzen lassen. Jetzt wird ohne richtige PIN nichts angezeigt, und
  nach fünf falschen wartet der PC vor der nächsten, jedes Mal länger. Schon gekoppelte Geräte bleiben gekoppelt.
- **„Gekoppelte Geräte vergessen“ wirkt sofort,** nicht erst nach einem Neustart des Dienstes.
- **Lange PC-Namen verstecken den PC nicht mehr.** Mit vielen Umlauten oder Emojis verschwand SynqX aus der Liste am
  iPhone, Namen mit Punkt erschienen falsch. Beides geht jetzt, und im Namensfeld lassen sich Emojis eintippen.
- **Zwei PCs mit demselben Namen** im selben Netz: Der zweite nennt sich „SynqX (2)“. Der Warte-Bildschirm zeigt den
  Namen, der wirklich in der Liste am iPhone steht.
- **PCs mit externem Hyper-V-Switch** werden von iPhone und iPad gefunden.
- **Neu: Einstellungen ohne Maus.** Strg + , öffnet sie, der Rest geht mit Tab, Pfeiltasten, Eingabe und Leertaste. Ein
  deutlicher Rahmen zeigt die gewählte Zeile (Windows).
- **Neu: Hilfe beim ersten Verbinden.** War noch nie ein Gerät verbunden, nennt der Warte-Bildschirm nach 45 Sekunden die
  häufigsten Gründe.
- **Der Ton bleibt beim Bild.** Nach einem WLAN-Aussetzer hing der Ton bisher bis zum nächsten Verbinden hinterher (in
  der Messung 0,15 Sekunden). Jetzt holt er von selbst in rund zwei Minuten auf, ohne Lücken und ohne dass man es
  hört. An Geräten, die nicht mit 44,1 kHz laufen, knackt die Linux-Version nicht mehr.
- **Nach einem Abbruch schneller wieder verbunden.** Verschwand das iPhone (WLAN weg, Wechsel ans Kabel), war der Dienst
  manchmal über drei Sekunden blockiert. Jetzt ist er nach 0,3 Sekunden wieder frei.
- **Der AirPlay-Dienst stürzt nicht mehr ab,** wenn ein Gerät beschädigte Bilddaten schickt oder bei ausgeschalteter PIN
  eine Kopplung versucht.
- **Windows-Nachfrage beim Update abgelehnt?** SynqX bleibt offen und bietet das Update wieder an, statt zu verschwinden.
- Vollbild, Mini- oder Präsentationsmodus verlassen, nachdem ein Monitor abgesteckt wurde: Das Fenster landet nicht mehr
  dort, wo es niemand sieht.
- SynqX startet auch auf PCs ohne nutzbare Grafikkarte (virtuelle Maschine, fehlender Treiber), nur langsamer.
- Kann der AirPlay-Dienst seinen Port nicht wieder öffnen, startet er von selbst neu, statt vergeblich zu warten.
- Fehlerberichte machen Hardware-Adressen und den Benutzernamen in Pfaden unkenntlich. FFmpeg ist auf 7.1.6 aktualisiert
  (Sicherheitskorrekturen).

## 2.0.1
**English**
- **Device frames closer to the real thing:** buttons, Dynamic Island, notch, camera and corner shape now follow Apple's
  own dimensional drawings for each model (iPhone 12 and later, SE, iPhone Duo and current iPads). Before, all models
  shared the same button positions. The corners have Apple's continuous curve instead of plain quarter circles.
- **Thinner colored edge:** the metal rim is about a third slimmer and has a contour and a light edge like real metal.
- **Sharper frames:** all straight edges of frame and picture sit exactly on whole screen pixels and no longer look soft.
- New details: camera lens, earpiece, antenna lines, flush Camera Control, Home button in real size.
- **Fit to screen (Ctrl + F) makes the device larger:** its bottom edge now ends just above the taskbar. Resizing with
  Ctrl + mouse wheel goes up to the same size.
- **Cable without hotspot connects much faster:** Windows no longer checks the cable address for duplicates first (about
  3 seconds), and devices that are already set up are no longer kept waiting for a fixed time.
- **The PC shows up on the iPhone and iPad sooner:** network changes are noticed at once instead of once a second, and the
  PC announces itself more often. After standby it announces itself again right away.
- After a restart of the AirPlay service the iPhone finds the PC again immediately, because it keeps its port. After a
  crash the service is back within half a second, and a frozen one is noticed after 15 instead of 30 seconds.
- **Android is recognized the moment it is plugged in** or USB debugging is allowed. Paired phones on the Wi-Fi are found
  faster too.
- **New: vivid colors (on by default).** The mirrored picture looks less dull on normal monitors: pale colors become
  stronger with slightly more contrast, while gray, white, already strong colors and skin tones stay natural. Turn it off
  under Settings → Picture to see exactly what the device sends.
- Android phones that do not state their brightness range no longer look gray and washed out; the older BT.601 color
  format is converted correctly.
- H.265 in Display P3 is converted to the monitor's colors instead of looking pale.

**Deutsch**
- **Geräterahmen näher am Original:** Tasten, Dynamic Island, Notch, Kamera und Eckform folgen jetzt je Modell Apples
  eigenen Maßzeichnungen (iPhone 12 und neuer, SE, iPhone Duo und aktuelle iPads). Vorher hatten alle Modelle dieselben
  Tastenpositionen. Die Ecken haben Apples stetige Rundung statt einfacher Viertelkreise.
- **Dünnerer farbiger Rand:** Die Metallkante ist rund ein Drittel schmaler und hat Kontur und Lichtkante wie echtes Metall.
- **Schärfere Rahmen:** Alle geraden Kanten von Rahmen und Bild liegen genau auf ganzen Bildschirmpixeln und wirken
  nicht mehr weich.
- Neue Details: Kameralinse, Hörer, Antennenstreifen, bündige Kamerasteuerung, Home-Taste in echter Größe.
- **An Bildschirm anpassen (Strg + F) macht das Gerät größer:** Der untere Rand endet jetzt knapp über der Taskleiste.
  Mit Strg + Mausrad geht es bis zur gleichen Größe.
- **Kabel ohne Hotspot verbindet deutlich schneller:** Windows prüft die Adresse am Kabel nicht mehr erst auf Doppelte
  (rund 3 Sekunden), und schon eingerichtete Geräte warten nicht mehr eine feste Zeit.
- **Der PC taucht am iPhone und iPad früher auf:** Änderungen am Netzwerk werden sofort statt im Sekundentakt bemerkt, und
  der PC meldet sich öfter. Nach dem Standby meldet er sich gleich neu an.
- Nach einem Neustart des AirPlay-Dienstes findet das iPhone den PC sofort wieder, weil der Port gleich bleibt. Nach einem
  Absturz ist der Dienst nach einer halben Sekunde zurück, ein Hänger fällt nach 15 statt 30 Sekunden auf.
- **Android wird im Moment des Ansteckens erkannt**, ebenso sobald USB-Debugging erlaubt ist. Gekoppelte Handys im WLAN
  werden auch schneller gefunden.
- **Neu: Kräftige Farben (standardmäßig an).** Das gespiegelte Bild wirkt auf normalen Monitoren weniger trüb: Blasse
  Farben werden kräftiger, dazu etwas mehr Kontrast. Grau, Weiß, schon kräftige Farben und Hauttöne bleiben natürlich.
  Unter Einstellungen → Bild abschaltbar, dann siehst du genau das, was das Gerät sendet.
- Android-Handys, die ihren Helligkeitsbereich nicht angeben, wirken nicht mehr grau und ausgewaschen; das ältere
  Farbformat BT.601 wird richtig umgerechnet.
- H.265 in Display P3 wird in die Farben des Monitors umgerechnet und wirkt nicht mehr blass.

## 2.0.0
**English**
- **New look:** the settings are split into clear pages (picture, window & modes, general, connection, shortcuts, help)
  in readable size. Before, everything was squeezed into one long list and scaled down to about half size.
- The waiting screen shows an icon and the steps for connecting one below the other, also for USB, Android, sound only
  and network problems. The PIN appears in large single digits.
- The side bar is readable on light desktops too, with clearer icons. Pages change with a smooth transition; if
  animations are off in Windows, the waves on the waiting screen stay off as well. Linux has the same pages.
- Case colors have English names when the app is set to English.
- **New: iPad support.** An iPad now appears in its own frame instead of a small picture inside a phone: 36 models from
  2017 on with real dimensions, bezels, Home button or front camera, buttons and case colors. The frame follows portrait
  and landscape, also when the iPad connects in landscape. Older and future iPads get a matching generic frame.
- Photos and videos on the iPad are recognized separately from the full screen, so the frame keeps its shape.
- **Sharper iPad picture in landscape:** with resolution “Auto”, SynqX asks an iPad for up to 2752 instead of 2160 pixels
  of width. iPhones and Android phones keep their previous resolution.
- Rotating never makes the device larger than the screen: fitted to the screen in landscape, a portrait photo used to grow
  past the top and bottom edge. It now shrinks to fit and returns to its previous size afterwards (iPhone and Android too).
- **iPhone Duo (closed):** the camera hole no longer covers the mirrored picture. It only shows on the waiting screen, like
  the Dynamic Island.
- After an iPad, an unknown phone model no longer starts with the iPad's screen shape.
- Texts in the app mention the iPad or speak of the device.
- **The picture keeps running while you move the window.** Before, it froze until you let go of the phone.
- **SynqX restarts itself after a crash** (if it had been running for at least a minute) and tells you to reconnect.
- **Graphics problems heal themselves:** after a driver restart, or if drawing keeps failing, the picture output is
  rebuilt. A driver restart can no longer switch H.265 off by mistake.
- **SynqX no longer keeps the PC awake while it waits.** The sound device is only open while sound is playing; before,
  it was always open, which can stop Windows from going to sleep.
- **Safer updates:** the download is compared with the SHA256 checksum of the release before it is installed. SynqX
  now also looks for updates every 6 hours while running, not only at start, and “try again” downloads right away.
- **New: arrow up / down changes the volume.**
- Full screen fits again after the resolution or scaling changes. If a monitor is unplugged, the window comes back.
- A button only reacts if the mouse was pressed and released on it.
- Error reports no longer contain the PIN. Log entries show date and time. Settings can no longer be lost if the app
  is closed while saving.
- **USB cable (Personal Hotspot) is more reliable:**
  - The waiting screen now tells you when an iPhone or iPad is on the cable and what is still missing.
  - Plugging in and out is noticed within about a second (before: up to 3 seconds), and the PC announces itself several
    times. After a quick unplug and replug the PC is found again.
  - When the cable is pulled while mirroring, SynqX notices after about 5 seconds instead of 15 and is ready again.
  - The firewall is opened for the device on the cable only, so the hotspot network no longer has to be set to Private.
  - Other devices on the Wi-Fi can still find the PC while an iPhone is on the cable.
  - The AirPlay service also starts when the PC has no network at all yet.
  - USB priority now also works on Linux.
- **New: USB cable without Personal Hotspot (Windows 11).** iPads without cellular can now mirror over the cable too. Turn
  it on under Settings → Connection. No third-party driver is needed. While it is on, Windows cannot import photos from
  the device over the cable; turning it off restores everything.
- The performance overlay (Ctrl + I) shows whether the picture comes over USB or Wi-Fi/LAN.
- **Android connection rebuilt.** If the connection drops, the last picture stays and SynqX finds the
  phone again by itself. Pull the cable and it continues over Wi-Fi (once paired); plug it back in and it returns to USB.
- **Android: sharper picture and cleaner sound.** The data rate is more than doubled over USB and adapts to slow Wi-Fi;
  sound is converted with a proper filter instead of simple interpolation.
- **Android: more phones work.** If a phone cannot handle the best settings, SynqX tries simpler ones by itself.
- Android no longer stays invisible after an iPhone was mirroring, and their sound no longer mixes.
- Resolution and frame rate now also apply to Android immediately. Changing the name or PIN no longer interrupts it.
- New in Settings after disconnecting: **Reconnect Android**, without plugging in again.
- Android phones stay awake while mirroring and charging; their own setting is restored afterwards.

**Deutsch**
- **Neues Aussehen:** Die Einstellungen sind auf übersichtliche Seiten verteilt (Bild, Fenster & Modi, Allgemein,
  Verbindung, Tastenkürzel, Hilfe) und gut lesbar. Bisher steckte alles in einer langen Liste, die etwa auf halbe Größe
  verkleinert war.
- Der Warte-Bildschirm zeigt ein Symbol und die Schritte zum Verbinden untereinander, auch bei USB, Android, reinem Ton
  und Netzwerkproblemen. Die PIN erscheint in großen einzelnen Ziffern.
- Die Seitenleiste ist auch auf hellem Desktop gut lesbar und hat klarere Symbole. Seiten wechseln mit weichem Übergang;
  sind Animationen in Windows aus, bleiben auch die Wellen auf dem Warte-Bildschirm aus. Linux hat dieselben Seiten.
- Gehäusefarben heißen auf Englisch auch englisch, wenn die App auf Englisch steht.
- **Neu: iPad-Unterstützung.** Ein iPad erscheint jetzt in seinem eigenen Rahmen statt als kleines Bild in einem Handy:
  36 Modelle ab 2017 mit echten Maßen, Rändern, Home-Taste bzw. Frontkamera, Tasten und Gehäusefarben. Der Rahmen folgt
  Hoch- und Querformat, auch wenn das iPad schon quer verbunden wird. Ältere und künftige iPads bekommen einen
  passenden allgemeinen Rahmen.
- Fotos und Videos am iPad werden vom ganzen Bildschirm unterschieden, der Rahmen behält dabei seine Form.
- **Schärferes iPad-Bild im Querformat:** Bei Auflösung „Auto“ fordert SynqX vom iPad bis zu 2752 statt 2160 Pixel Breite
  an. iPhones und Android-Handys behalten ihre bisherige Auflösung.
- Beim Drehen wird das Gerät nie mehr größer als der Bildschirm: Quer an den Bildschirm angepasst ragte es bei einem
  Hochformat-Foto oben und unten hinaus. Jetzt wird es passend kleiner und danach wieder so groß wie vorher (gilt auch
  für iPhone und Android).
- **iPhone Duo (zugeklappt):** Das Kameraloch verdeckt das gespiegelte Bild nicht mehr. Es ist nur noch im Warte-Bildschirm
  zu sehen, wie die Dynamic Island.
- Nach einem iPad startet ein unbekanntes Handy-Modell nicht mehr mit der Bildschirmform des iPads.
- Die Texte der App nennen auch das iPad oder sprechen vom Gerät.
- **Das Bild läuft weiter, während du das Fenster verschiebst.** Bisher stand es still, bis du das Handy losgelassen hast.
- **SynqX startet sich nach einem Absturz selbst neu** (wenn es mindestens eine Minute lief) und bittet dich, neu zu
  verbinden.
- **Grafikprobleme beheben sich selbst:** Nach einem Treiber-Neustart oder wenn das Zeichnen mehrmals scheitert, wird
  die Bildausgabe neu aufgebaut. Ein Treiber-Neustart kann H.265 nicht mehr versehentlich abschalten.
- **SynqX hält den PC beim Warten nicht mehr wach.** Das Tongerät ist nur noch offen, solange Ton kommt; bisher war es
  dauernd offen, das kann den Standby von Windows verhindern.
- **Sicherere Updates:** Der Download wird vor dem Installieren mit der SHA256-Prüfsumme des Releases verglichen. SynqX
  sucht jetzt auch im Betrieb alle 6 Stunden nach Updates, nicht nur beim Start, und „nochmal versuchen“ lädt sofort.
- **Neu: Pfeil hoch / runter ändert die Lautstärke.**
- Das Vollbild passt wieder, wenn sich Auflösung oder Skalierung ändern. Wird ein Monitor abgesteckt, kommt das Fenster
  zurück.
- Ein Knopf reagiert nur noch, wenn die Maustaste auf ihm gedrückt und losgelassen wurde.
- Fehlerberichte enthalten die PIN nicht mehr. Protokolle zeigen Datum und Uhrzeit. Einstellungen können nicht mehr
  verloren gehen, wenn die App beim Speichern beendet wird.
- **USB-Kabel (Persönlicher Hotspot) ist zuverlässiger:**
  - Der Warte-Bildschirm sagt jetzt, dass ein iPhone oder iPad am Kabel hängt und was noch fehlt.
  - Ein- und Ausstecken wird nach etwa einer Sekunde bemerkt (bisher bis zu 3), und der PC meldet sich mehrmals an.
    Nach schnellem Aus- und Einstecken wird der PC wieder gefunden.
  - Wird das Kabel beim Spiegeln abgezogen, merkt SynqX das nach etwa 5 statt 15 Sekunden und ist wieder bereit.
  - Die Firewall ist nur für das Gerät am Kabel freigegeben, das Hotspot-Netz muss nicht mehr auf Privat stehen.
  - Andere Geräte im WLAN finden den PC auch dann, wenn ein iPhone am Kabel hängt.
  - Der AirPlay-Dienst startet auch, wenn der PC noch gar kein Netzwerk hat.
  - Der USB-Vorrang gilt jetzt auch unter Linux.
- **Neu: USB-Kabel ohne Persönlichen Hotspot (Windows 11).** Damit spiegeln auch iPads ohne Mobilfunk übers Kabel.
  Einschalten unter Einstellungen → Verbindung. Ein fremder Treiber ist nicht nötig. Solange es an ist, kann Windows über
  das Kabel keine Fotos vom Gerät importieren; beim Ausschalten wird alles zurückgesetzt.
- Die Leistungsanzeige (Strg + I) zeigt, ob das Bild über USB oder WLAN/LAN kommt.
- **Android-Verbindung neu gebaut.** Reißt die Verbindung ab, bleibt das letzte Bild stehen und SynqX
  findet das Handy von selbst wieder. Kabel gezogen: weiter über WLAN (wenn einmal gekoppelt); wieder eingesteckt:
  zurück auf USB.
- **Android: schärferes Bild und saubererer Ton.** Die Datenrate ist per USB mehr als doppelt so hoch und passt sich
  langsamem WLAN an; der Ton wird mit einem richtigen Filter umgerechnet.
- **Android: mehr Handys funktionieren.** Kommt ein Handy mit den besten Einstellungen nicht zurecht, probiert SynqX
  von selbst einfachere.
- Android bleibt nicht mehr unsichtbar, nachdem ein iPhone gespiegelt hat, und der Ton beider mischt sich nicht mehr.
- Auflösung und Bildrate gelten jetzt auch für Android sofort. Name oder PIN ändern unterbricht es nicht mehr.
- Neu in den Einstellungen nach dem Trennen: **Android wieder verbinden**, ohne neu einzustecken.
- Android-Handys bleiben beim Spiegeln am Ladekabel wach; danach gilt wieder ihre eigene Einstellung.

## 1.7.1
**English**
- **Fit to screen (Ctrl + F) now centers the phone** on the current monitor's work area (without the taskbar).
  Before, the window was centered, but because the side bar sits to the right of the phone, the phone itself ended up
  slightly left of the middle. The window now shifts so the phone is exactly in the middle, and the side bar still
  stays fully on screen (in landscape the phone may be a few pixels smaller for that). Reset window size (Ctrl + 0)
  centers the phone the same way. Presentation mode, full screen and mini mode are unchanged; they are still left
  first, as before.

**Deutsch**
- **An Bildschirm anpassen (Strg + F) setzt das Handy jetzt genau in die Mitte** der Arbeitsfläche des aktuellen
  Monitors (ohne Taskleiste). Bisher war das Fenster mittig, durch die Seitenleiste rechts neben dem Handy stand das
  Handy selbst aber etwas links von der Mitte. Jetzt rückt das Fenster so, dass das Handy genau mittig steht, und die
  Seitenleiste bleibt trotzdem ganz auf dem Bildschirm (quer kann das Handy dafür ein paar Pixel kleiner werden).
  Fenstergröße zurücksetzen (Strg + 0) zentriert das Handy genauso. Präsentationsmodus, Vollbild und Mini-Modus
  bleiben unverändert und werden wie bisher zuerst verlassen.

## 1.7.0
**English**
- **New: presentation mode** for demos, screen recordings and presentations (Ctrl + P, or Settings → Window). The phone
  keeps its device frame and floats large and centered on the whole screen in front of a calm background – Dark,
  SynqX (dark violet with a soft glow) or Black, chosen in the settings. The side bar only appears when the mouse
  reaches the right edge, the mouse pointer hides after 2 seconds and Esc exits. The shortcut can be changed like the
  mini mode shortcut.
- **New: minimize animation.** Minimizing (yellow button, taskbar) now shrinks and fades the window smoothly, and it
  grows back when restored. Turned off automatically when animations are switched off in Windows.
- Holding down a shortcut no longer toggles a mode on and off repeatedly.
- **New: performance overlay** (Ctrl + I or Settings → Picture, off by default): a small card in the corner of the
  picture shows frame rate, largest gap, buffer, codec, GPU/CPU decoding and resolution. Never shown in presentation mode.
- **New: always on top** (Ctrl + T or Settings → Window, off by default).
- **More robust:** the AirPlay service is restarted with growing pauses (2 s up to 30 s) instead of in a tight loop and
  a clear message appears after repeated crashes; a hung service is detected by a heartbeat and restarted; a stuck video
  decoder is rebuilt automatically; Android keeps retrying (and restarts ADB) instead of giving up, and a connection lost
  mid-stream is reported; sound no longer reopens in a tight loop when an output device fails right away.
- **Updates fixed for 1.6.0 users:** the first 1.6.0 download was later replaced by a newer build with the same
  version number, so SynqX 1.6.0 never offered it. This version has a new number, so every older version updates again.

**Deutsch**
- **Neu: Präsentationsmodus** für Vorführungen, Bildschirmaufnahmen und Präsentationen (Strg + P oder Einstellungen →
  Fenster). Das Handy behält seinen Gerätrahmen und steht groß und mittig auf dem ganzen Bildschirm vor einem ruhigen
  Hintergrund – Dunkel, SynqX (dunkles Violett mit weichem Lichtschein) oder Schwarz, wählbar in den Einstellungen.
  Die Seitenleiste erscheint nur, wenn die Maus an den rechten Rand kommt, der Mauszeiger verschwindet nach
  2 Sekunden, Esc beendet. Das Kürzel lässt sich wie das Mini-Modus-Kürzel ändern.
- **Neu: Animation beim Minimieren.** Beim Minimieren (gelber Knopf, Taskleiste) schrumpft das Fenster und blendet
  weich aus, beim Wiederherstellen wächst es zurück. Sind Animationen in Windows ausgeschaltet, entfällt sie.
- Ein gedrückt gehaltenes Tastenkürzel schaltet einen Modus nicht mehr ständig an und aus.
- **Neu: Leistungsanzeige** (Strg + I oder Einstellungen → Bild, Standard aus): eine kleine Karte in der Bildecke zeigt
  Bildrate, größte Lücke, Puffer, Videoformat, Dekodierung per Grafikkarte/Prozessor und Auflösung. Im
  Präsentationsmodus nie sichtbar.
- **Neu: Immer im Vordergrund** (Strg + T oder Einstellungen → Fenster, Standard aus).
- **Robuster:** Der AirPlay-Dienst wird mit wachsenden Pausen (2 s bis 30 s) neu gestartet statt in einer Schleife,
  nach wiederholten Abstürzen erscheint ein klarer Hinweis; ein hängender Dienst wird per Lebenszeichen erkannt und neu
  gestartet; ein festgefahrener Video-Decoder wird automatisch neu angelegt; Android versucht es weiter (und startet ADB
  neu), statt aufzugeben, und ein Abbruch mitten im Spiegeln wird gemeldet; der Ton öffnet sich nicht mehr in einer
  Schleife neu, wenn ein Ausgabegerät sofort wieder ausfällt.
- **Updates für 1.6.0-Nutzer repariert:** Der erste 1.6.0-Download wurde später durch einen neueren Stand mit derselben
  Versionsnummer ersetzt, deshalb bot SynqX 1.6.0 ihn nie an. Diese Version hat eine neue Nummer, damit jede ältere
  Version wieder ein Update bekommt.

## 1.6.0 (13.12.2026)
**English**
- **New: SynqX for Linux.** Every release now contains two downloads: the Windows setup and a Linux AppImage
  (`SynqX-<version>-linux-x86_64.AppImage`, Ubuntu 22.04+, Debian 12+, Fedora 36+ and others). The Linux version works
  like the Windows version: iPhone over Wi-Fi or USB cable (Personal Hotspot), Android over USB or wireless pairing,
  the real device frame for every model, sound with volume control, smoothing against Wi-Fi stutter, photo/video mode,
  rotation, full screen, mini mode, the same settings and shortcuts and updates from GitHub – each app downloads its
  own file and replaces itself. On Linux the picture is decoded with FFmpeg.
- **iPhone Duo frame corrected (closed).** The bezel around the outer display was drawn about 5 mm wide all round,
  which made the closed phone look wrong. It now follows Apple's specifications (84.1 × 117.8 mm body, 5.4″ display
  with 1398 × 2034 pixels at 460 ppi): thin 2.75 mm bezel, the hinge on the left with a slightly wider metal strip and
  almost square screen corners on that side, large rounded corners on the right, the round camera hole in the top
  right corner (always visible, like on the real phone) and the buttons on the right edge. Open, the under-display
  camera is no longer drawn as a Dynamic Island.

**Deutsch**
- **Neu: SynqX für Linux.** Jedes Release enthält jetzt zwei Downloads: das Windows-Setup und ein Linux-AppImage
  (`SynqX-<Version>-linux-x86_64.AppImage`, Ubuntu ab 22.04, Debian ab 12, Fedora ab 36 u. a.). Die Linux-Version kann
  dasselbe wie die Windows-Version: iPhone per WLAN oder USB-Kabel (Persönlicher Hotspot), Android per USB oder
  kabellos, echter Gerätrahmen je Modell, Ton mit Lautstärkeregler, Glättung gegen WLAN-Ruckler, Foto-/Video-Modus,
  Drehen, Vollbild, Mini-Modus, dieselben Einstellungen und Tastenkürzel und Updates über GitHub – jede App lädt ihre
  eigene Datei und ersetzt sich selbst. Unter Linux wird das Bild mit FFmpeg dekodiert.
- **iPhone-Duo-Rahmen korrigiert (zugeklappt).** Der Rand um den Außenbildschirm war rundum etwa 5 mm breit
  gezeichnet, dadurch sah das zugeklappte Handy falsch aus. Jetzt nach Apples technischen Daten (Gehäuse
  84,1 × 117,8 mm, 5,4″-Bildschirm mit 1398 × 2034 Pixeln bei 460 ppi): schmaler Rand von 2,75 mm, Scharnier links mit
  etwas breiterer Metallleiste und fast eckigen Bildschirmecken auf dieser Seite, rechts große runde Ecken, das runde
  Kameraloch oben rechts (immer sichtbar wie am echten Gerät) und die Tasten am rechten Rand. Aufgeklappt wird die
  Kamera unter dem Display nicht mehr als Dynamic Island gezeichnet.

## 1.5.1 (12.12.2026)
**English**
- **Fixed: iPhone via USB cable showed no picture** (iOS 27, e.g. iPhone 17 Pro). Over the cable (Personal Hotspot) the
  iPhone now only sends H.265 video, but SynqX offered H.265 only when it was chosen in the settings – the iPhone
  connected, no picture appeared and it gave up after about 30 seconds. Now SynqX offers H.265 automatically as soon as
  the iPhone is connected by cable (if Windows can play H.265, i.e. the HEVC Video Extensions are installed).
  If the iPhone still asks for H.265, SynqX switches over by itself and asks you to reconnect once.
  Without the HEVC Video Extensions the waiting screen now says what is missing instead of failing silently.

**Deutsch**
- **Behoben: iPhone per USB-Kabel zeigte kein Bild** (iOS 27, z. B. iPhone 17 Pro). Übers Kabel (Persönlicher Hotspot)
  schickt das iPhone jetzt nur noch H.265, SynqX bot H.265 aber nur an, wenn es in den Einstellungen gewählt war – das
  iPhone verband sich, es kam kein Bild und nach etwa 30 Sekunden brach es ab. Jetzt bietet SynqX H.265 automatisch an,
  sobald das iPhone per Kabel verbunden ist (wenn Windows H.265 abspielen kann, also die HEVC-Videoerweiterung
  installiert ist). Verlangt das iPhone trotzdem H.265, stellt SynqX selbst um und bittet einmal ums Neuverbinden.
  Ohne HEVC-Videoerweiterung sagt der Warte-Bildschirm jetzt, was fehlt, statt still zu scheitern.

## 1.5.0 (10.12.2026)
**English**
- **Mini mode:** SynqX shrinks to a small borderless window in a corner of the screen that shows only the picture –
  great for a video on the side while you keep working. Turn it on with the new button in the sidebar or
  **Ctrl + M** (the shortcut can be changed in Settings → Window → Mini mode). Move it by dragging, resize it at the
  edges or with Ctrl + mouse wheel, and double-click (or the button in its corner, or Esc) to return.
  It behaves like a normal window (not always on top). Size and position are remembered.
- **First-start guide:** three short steps – network set to “Private” (checked automatically), firewall rule (checked
  automatically) and how to connect on the iPhone. Can be opened again any time: Settings → Help.
- **Error report:** Settings → Help → *Create error report …* saves a ZIP with the logs and basic PC information on the
  desktop, ready to send. Pairing keys are never included.
- **Short Wi-Fi drop-outs:** when the iPhone stops answering for a few seconds, a hint “Connection interrupted – waiting
  …” appears and SynqX keeps the connection open; it continues by itself when the Wi-Fi is back (“Reconnected”).
  If the connection is lost, the waiting screen says so and how to reconnect.
- **iPhone via USB:** the waiting screen shows when the iPhone’s Personal Hotspot is connected by cable
  (“iPhone connected via USB”) – the picture then comes over the cable.
- Action entries in the settings use Apple’s system blue again; destructive entries stay red.
- Keyboard shortcuts: Ctrl shortcuts no longer fire with AltGr (e.g. AltGr + 0 for “}”), Alt shortcuts are possible.
- GitHub: installer is built automatically (GitHub Actions) with SHA256 checksum, issue templates, security policy.

**Deutsch**
- **Mini-Modus:** SynqX wird zu einem kleinen randlosen Fenster in einer Bildschirmecke, das nur das Bild zeigt –
  ideal für ein Video nebenbei. Einschalten mit dem neuen Knopf in der Seitenleiste oder **Strg + M** (Kürzel änderbar
  unter Einstellungen → Fenster → Mini-Modus). Verschieben durch Ziehen, Größe an den Kanten oder mit Strg + Mausrad,
  zurück per Doppelklick (oder Knopf in der Ecke bzw. Esc). Verhält sich wie ein normales Fenster (nicht immer im
  Vordergrund). Größe und Position werden gemerkt.
- **Einrichtungshilfe beim ersten Start:** drei kurze Schritte – Netzwerk auf „Privat“ (wird geprüft),
  Firewall-Freigabe (wird geprüft) und Verbinden am iPhone. Jederzeit wieder unter Einstellungen → Hilfe.
- **Fehlerbericht:** Einstellungen → Hilfe → *Fehlerbericht erstellen …* legt eine ZIP mit Protokollen und Angaben
  zum PC auf den Desktop, fertig zum Verschicken. Kopplungsschlüssel sind nie dabei.
- **Kurze WLAN-Aussetzer:** Meldet sich das iPhone ein paar Sekunden nicht, erscheint „Verbindung unterbrochen –
  warte …“ und SynqX hält die Verbindung offen; ist das WLAN wieder da, geht es von selbst weiter („Wieder verbunden“).
  Reißt die Verbindung ab, sagt der Warte-Bildschirm, wie man neu verbindet.
- **iPhone per USB:** Der Warte-Bildschirm zeigt an, wenn der Persönliche Hotspot per Kabel verbunden ist
  („iPhone per USB-Kabel erkannt“) – das Bild kommt dann übers Kabel.
- Aktionen in den Einstellungen wieder im Systemblau von Apple; rote Einträge bleiben rot.
- Tastenkürzel: Strg-Kürzel lösen nicht mehr bei AltGr aus (z. B. AltGr + 0 für „}“), Alt-Kürzel sind möglich.
- GitHub: Setup wird automatisch gebaut (GitHub Actions) mit SHA256-Prüfsumme, Vorlagen für Fehlermeldungen und Wünsche, Sicherheitsrichtlinie.

## 1.4.0 (09.12.2026) – SynqX
**English**
- **New name and icon: iPhoneSpiegel is now SynqX.** Existing installations update automatically; settings,
  paired iPhones and the AirPlay identity are taken over (`%APPDATA%\iPhoneSpiegel` → `%APPDATA%\SynqX`),
  the program moves from `…\iPhoneSpiegel` to `…\SynqX`, old shortcuts and firewall rules are replaced.
- More robust: only one instance runs at a time (a second start brings the open window to the front),
  crashes and start errors are written to `app.log`, and start errors are shown in a message.
- Updates are found under both the new and the old repository name.
- New: **Fit to screen** (Ctrl + F or in the settings) makes the phone as big as the screen allows.
- Waiting screen and accent color now use the SynqX colors (indigo → violet).
- Fixed: closing the window or “Quit” in the tray now ends the app immediately (before, it sometimes kept running
  in the background until the next mouse movement).
- Shortcuts (Ctrl + F, Ctrl + 0, Ctrl + ,) also work when Ctrl is released very quickly.
- Long words in the waiting text shrink instead of sticking out over the screen edge; the settings panel is fully opaque.
- README in English and German, new logo.

**Deutsch**
- **Neuer Name und neues Symbol: aus iPhoneSpiegel wird SynqX.** Bestehende Installationen werden normal
  aktualisiert; Einstellungen, gekoppelte iPhones und die AirPlay-Kennung werden übernommen, das Programm
  zieht nach `…\SynqX` um, alte Verknüpfungen und Firewall-Regeln werden ersetzt.
- Robuster: Es läuft nur noch eine Instanz (ein zweiter Start holt das offene Fenster nach vorne),
  Abstürze und Startfehler landen im `app.log`, Startfehler werden angezeigt.
- Updates werden unter dem neuen und dem alten Repo-Namen gefunden.
- Neu: **An Bildschirm anpassen** (Strg + F oder in den Einstellungen) macht das Handy so groß wie der Bildschirm erlaubt.
- Warte-Bildschirm und Akzentfarbe in den SynqX-Farben (Indigo → Violett).
- Behoben: Fenster schließen bzw. „Beenden“ im Tray beendet die App sofort (vorher lief sie manchmal im
  Hintergrund weiter, bis die Maus bewegt wurde).
- Tastenkürzel (Strg + F, Strg + 0, Strg + ,) greifen auch, wenn Strg sehr schnell losgelassen wird.
- Lange Wörter im Warte-Text werden verkleinert statt über den Displayrand zu ragen; Einstellungen sind ganz deckend.

## 1.3.3 (09.12.2026)
- **Ton bei wackligem WLAN:** anpassender Ton-Puffer. Reißt der Ton ab, wird der Puffer größer (bis 300 ms)
  statt ständig zu knacken; bei gutem Netz schrumpft er wieder auf 40 ms
- Einstellungen und Android-Koppeln fast deckend: der Warte-Text scheint nicht mehr durch
- README: Bilder „Tastenkürzel“ und „Android koppeln“ neu aufgenommen

## 1.3.2 (09.12.2026)
- Android kabellos koppeln: × reagiert beim ersten Klick (vorher galt das Display als Fläche zum Fenster-Ziehen)
  und leuchtet beim Drüberfahren auf; Abbrechen wird im Log vermerkt

## 1.3.1 (09.12.2026)
- Android kabellos koppeln: Anleitung wird jetzt umgebrochen und ist ganz lesbar (quer: Text neben dem QR-Code)
- Koppeln lässt sich per Klick aufs Handy oder × abbrechen und schließt sich automatisch, wenn sich ein iPhone verbindet
- Einstellungen: Zurück-Pfeil auf der Seite „Tastenkürzel“ reagiert jetzt überall (vorher nur der Text);
  lange Namen auf der Seite „Tastenkürzel“ werden nicht mehr abgeschnitten
- README mit Bildern der App (ohne verbundenes Handy)

## 1.3.0 (09.12.2026)
- **Neues Aussehen im Apple-Stil:** Einstellungen wie bei iOS (Abschnitte, Karten, Segment-Auswahl, Schalter),
  Seitenleiste als Glas-Kapsel mit Ampel-Knöpfen (Schließen, Minimieren, Vollbild), runde Symbole.
  Schrift: SF Pro, falls auf dem PC installiert, sonst Segoe UI Variable
- **Animationen wie bei Apple (Federn):** Seitenleiste mit weichem Hover, Knöpfe federn beim Drücken,
  Pause ⇄ Play überblendet, Ein-/Ausklappen als fließende Kapsel, Hinweise gleiten herein. Einstellungen
  öffnen und schließen wie ein iOS-Blatt, Schalter und Segment-Auswahl gleiten. Das Handy erscheint beim
  Start mit leichtem Aufzoomen, das erste Bild blendet weich ein
- **Fenstergröße zurücksetzen** in den Einstellungen und per Strg + 0; neue Seite „Tastenkürzel“ in den
  Einstellungen; Strg + , öffnet die Einstellungen, M schaltet den Ton an/aus
- **Android:** Bildgröße wie beim iPhone (max. 2160, passt zum Windows-Decoder auch bei sehr hochauflösenden
  Handys), Verkaufsname des Handys statt Modellnummer, zuverlässigeres Finden im WLAN
- **Englisch:** App und Setup gibt es jetzt auf Deutsch und Englisch. Die Sprache wird automatisch aus
  dem Setup bzw. der Windows-Sprache übernommen und lässt sich in den Einstellungen ändern
- **Setup viel kleiner:** FFmpeg wird nur noch mit den Ton-Decodern (AAC/ALAC) fest eingebaut statt mit
  rund 70 DLLs aus MSYS2
- Videos/Fotos (z. B. Instagram-Storys) ragen nicht mehr mit eckigen Ecken über den Handy-Rahmen
- Auflösung „Maximal“ wieder entfernt: iOS schickt trotzdem höchstens 2160 Zeilen (getestet mit iPhone 16 Pro Max),
  sie war also gleich „Auto“

## 1.2.0 (09.12.2026)
- **iPhone per USB-Kabel (Test):** Persönlicher Hotspot an, Kabel dran – die App meldet sich jetzt auf
  allen Netzwerkkarten an und bevorzugt die USB-Verbindung (weniger Ruckeln als WLAN)
- **Android per USB (Test):** Android-Handy mit eingeschaltetem USB-Debugging anstecken, es wird
  automatisch gespiegelt (Bild, ab Android 11 auch Ton). Nutzt den scrcpy-Server, ohne Steuerung
- **Android kabellos (Test):** Einmal per QR-Code aus dem Menü koppeln (Kabelloses Debugging,
  ab Android 11), danach verbindet sich das Handy im WLAN von selbst
- PC geht beim Spiegeln nicht mehr in den Standby, Bildschirmschoner bleibt aus
- Hinweis im Warte-Bildschirm, wenn das Netzwerk in Windows auf „Öffentlich“ steht
  (dann findet das iPhone den PC meist nicht)
- **Pause repariert:** Das Bild bleibt jetzt wirklich stehen (vorher lief es weiter)
- Glättung „Auto“ (statt „Leicht“): Der Puffer passt sich den WLAN-Schwankungen an, weniger Ruckeln
- Setup entfernt alte Firewall-Regeln der App (auch Blockier-Regeln einer weggeklickten Windows-Nachfrage)
- **Notch in echter Größe je Modell:** iPhone 13/14/16e haben jetzt die schmalere Notch (vorher sah sie aus wie beim
  iPhone 11), XR/11 die etwas größere, mit runden Übergängen wie am echten Gerät
- **Auflösung „Maximal“:** das iPhone kann in voller Bildschirmauflösung senden (z. B. 1206×2622 statt 994×2160)
- H.265: Bildgröße wird dem Decoder mitgegeben (Microsofts H.265-Decoder verlangt sie); geht H.265 trotzdem nicht,
  wechselt die App automatisch auf H.264
- H.265 als Videoformat wählbar (Menü → Videoformat), schärferes Bild bei gleicher Datenmenge.
  Braucht die HEVC-Videoerweiterung von Microsoft; ohne sie bleibt die App automatisch bei H.264

## 1.1.0 (09.12.2026)
- **Update-Funktion:** Die App sucht beim Start nach einer neuen Version und installiert sie per Klick
  (lädt das Setup, ersetzt die alte Version, startet neu). Abschaltbar im Menü
- Neues Setup ersetzt die alte Version sauber im selben Ordner, Einstellungen bleiben erhalten
- Exakter Rahmen für jedes iPhone ab iPhone 8 bis iPhone 18 Pro Max, inklusive iPhone Duo (faltbar, zu-/aufgeklappt)
- Gehäusefarbe im Einstellungsmenü wählbar, je Modell gemerkt; letztes iPhone wird schon beim Start gezeichnet
- Größe an allen Kanten und Ecken ziehbar, dazu Strg + Mausrad
- Vollbild verlassen nach dem Drehen stellt die richtige Größe wieder her
- Schnelleres Verbinden (Decoder wird nur einmal angelegt)
- Fotos/Videos: Rand-Erkennen ohne Ruckeln
- Fensterposition wird sofort gespeichert, Tray-Symbol übersteht Explorer-Neustarts
- Umlaute im AirPlay-Namen werden richtig angezeigt

## 1.0.0 (09.12.2026)
- Erste Version: Spiegeln per AirPlay mit Ton, Hardware-Dekodierung, automatisches Drehen,
  Foto-/Video-Modus, Einstellungsmenü, Glättung, PIN-Kopplung, Tray, Installer
