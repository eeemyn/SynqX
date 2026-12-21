//! Schalter „Kabel ohne Hotspot“: richtet das Hilfsprogramm synqx-kabel (crates/kabel) ein oder entfernt es.
//!
//! Das Hilfsprogramm läuft als Windows-Dienst, weil die Umstellung am USB Adminrechte braucht. SynqX selbst
//! läuft ohne. Es fragt erst nach und startet das Hilfsprogramm dann mit der Windows-Nachfrage (UAC).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use airplay::lang::tr;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Switch {
    #[default]
    Off = 0,
    On = 1,
    /// wird gerade ein- oder ausgeschaltet
    Busy = 2,
}

/// Stand des Dienstes (Wert „Stand“, siehe crates/kabel/src/dienst.rs)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Work {
    Idle,
    Working,
    Failed,
}

static SWITCH: AtomicU8 = AtomicU8::new(0);
/// Rückmeldung für das Menü, einmal abzuholen
static NOTE: Mutex<Option<&'static str>> = Mutex::new(None);

fn dword(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut len = 4u32;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, path, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut len)).is_ok() }.then_some(v)
}

fn installed() -> bool {
    dword(w!("SYSTEM\\CurrentControlSet\\Services\\SynqXKabel"), w!("Start")).is_some()
}

pub fn switch() -> Switch {
    match SWITCH.load(Ordering::Relaxed) {
        0 => Switch::Off,
        1 => Switch::On,
        _ => Switch::Busy,
    }
}

pub fn work() -> Work {
    match dword(w!("SOFTWARE\\SynqX\\Kabel"), w!("Stand")) {
        Some(1) => Work::Working,
        Some(3) => Work::Failed,
        _ => Work::Idle,
    }
}

/// Jede Sekunde vom Netz-Thread: ist der Dienst eingerichtet? true = etwas hat sich geändert
pub fn poll() -> bool {
    let now = installed() as u8;
    // „Busy“ beendet nur der Thread, der es gesetzt hat
    let changed = SWITCH.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |old| (old != 2 && old != now).then_some(now)).is_ok();
    changed || NOTE.lock().is_ok_and(|n| n.is_some())
}

pub fn take_note() -> Option<&'static str> {
    NOTE.lock().ok()?.take()
}

fn helper() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join("synqx-kabel.exe");
    p.is_file().then_some(p)
}

/// Ein- oder ausschalten. Gibt den Text fürs Menü zurück; alles Weitere läuft im Hintergrund, damit das
/// Bild währenddessen weiterläuft.
pub fn toggle() -> &'static str {
    let on = match switch() {
        Switch::Busy => return tr("Bitte im Fenster von Windows bestätigen", "Please confirm in the Windows dialog"),
        s => s == Switch::Off,
    };
    if on && crate::bericht::windows_build() < 22000 {
        return tr("Kabel ohne Hotspot braucht Windows 11", "Cable without hotspot needs Windows 11");
    }
    let Some(exe) = helper() else {
        return tr("Hilfsprogramm fehlt. Bitte SynqX neu installieren", "Helper is missing. Please reinstall SynqX");
    };
    SWITCH.store(2, Ordering::Relaxed);
    let started = std::thread::Builder::new().name("kabel".into()).spawn(move || {
        let note = if ask(on) { run(&exe, on) } else { None };
        if let Ok(mut n) = NOTE.lock() {
            *n = note;
        }
        SWITCH.store(installed() as u8, Ordering::Relaxed);
    });
    if started.is_err() {
        SWITCH.store(installed() as u8, Ordering::Relaxed);
    }
    ""
}

fn ask(on: bool) -> bool {
    let text = if on {
        tr(
            "Damit verbindest du ein iPad oder iPhone per USB-Kabel, ohne den Persönlichen Hotspot.\n\n\
             • SynqX richtet dafür einen kleinen Windows-Dienst ein. Ein fremder Treiber wird nicht installiert.\n\
             • Solange es an ist, kann Windows über das Kabel keine Fotos vom Gerät importieren.\n\
             • Du kannst es hier jederzeit ausschalten, dann wird alles zurückgesetzt.\n\n\
             Windows fragt gleich nach Administratorrechten. Jetzt einschalten?",
            "This connects an iPad or iPhone over the USB cable without Personal Hotspot.\n\n\
             • SynqX sets up a small Windows service for it. No third-party driver is installed.\n\
             • While it is on, Windows cannot import photos from the device over the cable.\n\
             • You can turn it off here at any time; everything is then restored.\n\n\
             Windows will ask for administrator rights. Turn it on now?",
        )
    } else {
        tr(
            "Kabel ohne Hotspot ausschalten?\n\nBitte zuerst das Gerät vom Kabel abziehen. Alle Änderungen werden zurückgesetzt.",
            "Turn off cable without hotspot?\n\nPlease unplug the device first. All changes will be restored.",
        )
    };
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("SynqX"), MB_OKCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) == IDOK }
}

fn run(exe: &std::path::Path, on: bool) -> Option<&'static str> {
    let file = HSTRING::from(exe.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if on { w!("einrichten") } else { w!("entfernen") },
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let failed = if on {
        tr("Einschalten hat nicht geklappt", "Could not turn it on")
    } else {
        tr("Nicht ganz zurückgesetzt. Gerät abziehen, nochmal versuchen", "Not fully restored. Unplug the device and try again")
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            // Windows-Nachfrage mit „Nein“ beantwortet: kein Fehler
            return if GetLastError() == ERROR_CANCELLED { None } else { Some(failed) };
        }
        let mut code = 1u32;
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Some(match (code, on) {
            (0, true) => tr("Eingeschaltet. Gerät jetzt per Kabel anstecken", "Turned on. Now plug in the device"),
            (0, false) => tr("Ausgeschaltet, alles zurückgesetzt", "Turned off, everything restored"),
            _ => failed,
        })
    }
}
