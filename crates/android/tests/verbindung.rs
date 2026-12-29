//! Spielt echte Verbindungsabläufe mit einem nachgestellten ADB-Dienst und Handy durch:
//! Kabel ziehen, WLAN weg, iPhone kommt dazwischen, Encoder streikt. Ohne Handy und ohne adb.

mod nachbau;

use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use nachbau::*;

#[test]
fn ablaeufe() {
    let (f, seen, w, sound) = start();
    let step = |t: &str| println!("--- {t}");

    step("einstecken");
    std::thread::sleep(Duration::from_millis(700)); // mitten im Warten, nicht beim Start
    let plugged = Instant::now();
    f.usb.store(true, Ordering::SeqCst);
    assert_eq!(seen.until("Bild", 5), ["Client Google Pixel 8", "Connected", "Codec H.265 972x2160", "Schlüsselbild", "Bild"]);
    println!("Bild {} ms nach dem Einstecken", plugged.elapsed().as_millis());
    assert_eq!(f.pushed.lock().unwrap().len(), 100_000);
    assert!(f.last_start().contains("video_bit_rate=30000000") && f.last_start().contains("max_fps=120 max_size=3200"));

    step("Drehen: Das Handy meldet die Richtung, auch von quer nach quer");
    std::thread::sleep(Duration::from_millis(200));
    seen.drain();
    for (zeile, soll) in [
        ("972x2160 [rotation=0] -> 2160x972 [rotation=1]", "Turned(-1)"),
        ("2160x972 [rotation=1] -> 2160x972 [rotation=3]", "Turned(1)"),
        ("2160x972 [rotation=3] -> 972x2160 [rotation=0]", "Turned(0)"),
    ] {
        f.out.lock().unwrap().as_mut().unwrap().write_all(format!("[server] VERBOSE: DisplayMonitor: {zeile}\n").as_bytes()).unwrap();
        seen.until(soll, 2);
    }

    step("Bild steht still: kein falscher Alarm");
    f.still.store(true, Ordering::SeqCst);
    assert_eq!(seen.other(6), Vec::<String>::new());
    f.still.store(false, Ordering::SeqCst);
    assert_eq!(f.starts(), 1);
    assert!(sound.load(Ordering::SeqCst) > 0);

    step("Kabel gezogen, WLAN übernimmt");
    f.wifi_seen.store(true, Ordering::SeqCst);
    seen.drain();
    f.unplug(USB);
    let v = seen.until("Stall(false)", 12);
    assert!(v.contains(&"Stall(true)".to_string()) && !v.contains(&"Disconnected".to_string()), "{v:?}");
    seen.until("Schlüsselbild", 2);
    assert!(f.last_start().contains("max_size=2560 video_bit_rate=12000000"));

    step("Kabel wieder dran: ohne Hinweis zurück auf USB");
    f.usb.store(true, Ordering::SeqCst);
    let v = seen.until("Schlüsselbild", 6);
    assert_eq!(v, ["Bild", "Schlüsselbild"]);
    assert!(f.last_start().contains("video_bit_rate=30000000"));

    step("nur WLAN, dann antwortet das Handy nicht mehr");
    f.unplug(USB);
    seen.until("Stall(false)", 12);
    f.dead.store(true, Ordering::SeqCst);
    seen.until("Stall(true)", 10);
    std::thread::sleep(Duration::from_secs(7));
    f.dead.store(false, Ordering::SeqCst);
    let v = seen.until("Stall(false)", 15);
    assert!(!v.contains(&"Disconnected".to_string()), "{v:?}");

    step("WLAN zu langsam: weniger Datenrate, ohne Hinweis");
    seen.until("Bild", 5); // das erste Bild der neuen Übertragung abwarten
    seen.drain();
    f.slow.store(true, Ordering::SeqCst);
    let v = seen.until("Schlüsselbild", 10);
    assert_eq!(v, ["Bild", "Schlüsselbild"]);
    f.slow.store(false, Ordering::SeqCst);
    assert!(f.last_start().contains("video_bit_rate=7200000"), "{}", f.last_start());

    step("neue Einstellungen wirken sofort");
    w.set_options(60, 1920, true);
    seen.until("Schlüsselbild", 5);
    assert!(f.last_start().contains("max_fps=60 max_size=1920"));

    step("iPhone kommt dazwischen, danach ist Android wieder dran");
    w.hold(true);
    seen.until("Disconnected", 3);
    let n = f.starts();
    assert_eq!(seen.other(2), Vec::<String>::new());
    assert_eq!(f.starts(), n);
    w.hold(false);
    assert_eq!(seen.until("Schlüsselbild", 5)[0], "Client Google Pixel 8");

    step("vom Nutzer getrennt");
    w.disconnect();
    seen.until("Disconnected", 3);
    assert!(w.paused());
    assert_eq!(seen.other(2), Vec::<String>::new());
    w.resume();
    seen.until("Schlüsselbild", 5);

    step("WLAN aus und Handy weg: nach kurzer Zeit abmelden");
    f.wifi_seen.store(false, Ordering::SeqCst);
    f.unplug(WIFI);
    let v = seen.until("Disconnected", 25);
    assert!(v.contains(&"Stall(true)".to_string()), "{v:?}");

    step("Encoder streikt erst: einfachere Einstellungen");
    f.broken.store(2, Ordering::SeqCst);
    f.usb.store(true, Ordering::SeqCst);
    seen.until("Schlüsselbild", 40);
    assert!(f.last_start().contains("video_bit_rate=8000000"), "{}", f.last_start());

    stop(w);
}
