//! Menü am Symbol neben der Uhr.
//!
//! `TrackPopupMenu` kehrt erst zurück, wenn das Menü zu ist. Im Haupt-Thread stünde so lange das gespiegelte Bild
//! still, und die Videodaten stauten sich. Darum bekommt das Menü einen eigenen Thread mit eigenem, unsichtbarem
//! Fenster und meldet die Wahl als Nachricht an das Hauptfenster.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static OPEN: AtomicBool = AtomicBool::new(false);

/// Menü an der Mausposition öffnen. `items`: (Text, Nummer), Nummer 0 = Trennlinie.
/// Die Wahl kommt als Nachricht `msg` (WPARAM = Nummer) bei `owner` an. Ist schon eins offen, passiert nichts.
pub fn open_menu(owner: HWND, msg: u32, items: Vec<(&'static str, usize)>) {
    if OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let owner = owner.0 as isize;
    let started = std::thread::Builder::new().name("tray".into()).spawn(move || {
        let chosen = unsafe { show(&items) }.unwrap_or(0);
        OPEN.store(false, Ordering::SeqCst);
        if chosen != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(owner as *mut _)), msg, WPARAM(chosen), LPARAM(0)) };
        }
    });
    if started.is_err() {
        OPEN.store(false, Ordering::SeqCst);
    }
}

unsafe fn show(items: &[(&str, usize)]) -> Result<usize> {
    let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
    let r = CreatePopupMenu().map(|menu| {
        for (text, id) in items {
            let _ = match id {
                0 => AppendMenuW(menu, MF_SEPARATOR, 0, None),
                _ => AppendMenuW(menu, MF_STRING, *id, &HSTRING::from(*text)),
            };
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // ohne Vordergrund ginge das Menü bei einem Klick daneben nicht zu
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, Some(0), hwnd, None);
        let _ = DestroyMenu(menu);
        cmd.0.max(0) as usize
    });
    let _ = DestroyWindow(hwnd);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    unsafe extern "system" fn count(h: HWND, l: LPARAM) -> BOOL {
        let mut name = [0u16; 32];
        let n = GetClassNameW(h, &mut name) as usize;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if String::from_utf16_lossy(&name[..n]) == "#32768" && pid == std::process::id() && IsWindowVisible(h).as_bool() {
            *(l.0 as *mut isize) = h.0 as isize;
        }
        true.into()
    }

    fn menu_window() -> isize {
        let mut found = 0isize;
        unsafe {
            let _ = EnumWindows(Some(count), LPARAM(&mut found as *mut _ as isize));
        }
        found
    }

    fn wait(f: impl Fn() -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Der aufrufende Thread läuft weiter, während das Menü offen ist, und bekommt die Wahl als Nachricht
    #[test]
    fn menue_haelt_nichts_an() {
        unsafe {
            let Ok(owner) = CreateWindowExW(Default::default(), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None) else {
                return println!("übersprungen: kein Desktop");
            };
            let t = Instant::now();
            open_menu(owner, WM_APP + 9, vec![("Eins", 1), ("", 0), ("Zwei", 2)]);
            assert!(t.elapsed() < Duration::from_millis(500), "der Aufruf wartet auf das Menü");
            if !wait(|| menu_window() != 0) {
                return println!("übersprungen: Menü lässt sich hier nicht öffnen");
            }
            let menu = HWND(menu_window() as *mut _);
            // ersten Eintrag mit der Tastatur wählen
            for key in [0x28usize, 0x0D] {
                let _ = PostMessageW(Some(menu), WM_KEYDOWN, WPARAM(key), LPARAM(0));
            }
            let chosen = std::cell::Cell::new(0);
            assert!(wait(|| {
                let mut msg = MSG::default();
                let got = PeekMessageW(&mut msg, Some(owner), WM_APP + 9, WM_APP + 9, PM_REMOVE).as_bool();
                chosen.set(msg.wParam.0);
                got
            }));
            assert_eq!(chosen.get(), 1);
            assert!(wait(|| !OPEN.load(Ordering::SeqCst)), "danach lässt es sich wieder öffnen");
            let _ = DestroyWindow(owner);
        }
    }
}
