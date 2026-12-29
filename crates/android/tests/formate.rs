//! Wechsel zwischen H.265 und H.264 mit dem nachgestellten Handy: PC oder Handy schafft H.265 nicht.

mod nachbau;

use std::sync::atomic::Ordering;

use nachbau::*;

#[test]
fn h265_und_zurueck() {
    let (f, seen, w, _) = start();
    let step = |t: &str| println!("--- {t}");

    f.usb.store(true, Ordering::SeqCst);
    seen.until("Codec H.265 972x2160", 5);

    step("PC schafft H.265 nicht: im laufenden Betrieb zu H.264, die App erfährt das neue Format");
    seen.drain();
    w.set_options(60, 3200, false);
    let v = seen.until("Schlüsselbild", 5);
    assert!(v.ends_with(&["Codec H.264 972x2160".into(), "Schlüsselbild".into()]), "{v:?}");
    assert!(f.last_start().contains("video_codec=h264") && f.last_start().contains("max_size=2304"), "{}", f.last_start());
    w.set_options(60, 1920, true);
    seen.until("Codec H.265 972x2160", 5);

    step("Handy kann kein H.265: sofort weiter mit H.264, beim nächsten Mal gleich");
    w.disconnect();
    seen.until("Disconnected", 3);
    f.no_h265.store(true, Ordering::SeqCst);
    let n = f.starts();
    w.resume();
    seen.until("Codec H.264 972x2160", 10);
    assert_eq!(f.starts(), n + 2);
    w.disconnect();
    seen.until("Disconnected", 3);
    w.resume();
    seen.until("Codec H.264 972x2160", 10);
    assert_eq!(f.starts(), n + 3);

    stop(w);
}
