//! Windows-Dienst: einrichten, entfernen, laufen lassen

use std::collections::HashSet;
use std::ffi::c_void;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemDirectoryW};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND};

use crate::reg::{self, Value};
use crate::{dhcp, geraet, netz};

const NAME: PCWSTR = w!("SynqXKabel");
const RULE_AIRPLAY: &str = "SynqX AirPlay Kabel";
const RULE_DHCP: &str = "SynqX Kabel Adresse";
/// Zustand für die Oberfläche (HKLM\SOFTWARE\SynqX\Kabel, Wert „Stand“; siehe crates/app/src/netz.rs)
#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle = 0,
    Working = 1,
    Ready = 2,
    Failed = 3,
}

/// So oft wird nachgesehen, ob ein Schritt fertig ist
const STEP: Duration = Duration::from_millis(100);

static STOP: AtomicBool = AtomicBool::new(false);
/// Der PC ist aus dem Standby aufgewacht (noch nicht behandelt)
static RESUMED: AtomicBool = AtomicBool::new(false);
static HANDLE_: AtomicIsize = AtomicIsize::new(0);

pub fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Bis zu `secs` Sekunden warten, bis die Bedingung stimmt (false = nicht eingetreten oder Dienst endet)
pub fn wait_for(secs: u32, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs as u64);
    loop {
        if done() {
            return true;
        }
        if stopped() || Instant::now() >= end {
            return false;
        }
        std::thread::sleep(STEP);
    }
}

/// Programm aus System32 ohne Fenster und Ausgabe. Voller Pfad vom System statt aus der Umgebung: mit
/// Adminrechten darf kein gleichnamiges Programm aus einem anderen Ordner starten.
pub fn system_tool(exe: &str) -> Command {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    let dir = if n > 0 && n < buf.len() { String::from_utf16_lossy(&buf[..n]) } else { r"C:\Windows\System32".into() };
    let mut c = Command::new(PathBuf::from(dir).join(exe));
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// Eigener Ordner unter „Programme“: Der Dienst läuft mit Systemrechten, sein Programm darf nur ein
/// Administrator ändern können, auch wenn SynqX selbst woanders installiert ist.
fn home() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        Some(PathBuf::from(s?).join("SynqX-Kabel"))
    }
}

/// Zeile ins Protokoll (kabel.log neben dem Programm, kommt in den Fehlerbericht). Ohne Seriennummern.
pub fn log(text: &str) {
    let Some(dir) = home() else { return };
    let file = dir.join("kabel.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::rename(&file, dir.join("kabel.alt.log"));
    }
    let t = unsafe { GetLocalTime() };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = writeln!(f, "[{:02}.{:02}. {:02}:{:02}:{:02}.{:03}] {text}", t.wDay, t.wMonth, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    }
}

fn set_state(s: State) {
    let _ = reg::set(geraet::BASE, "Stand", Some(&Value::dword(s as u32)));
}

pub fn start(command: &str) -> i32 {
    let r = match command {
        "einrichten" => install(),
        "aktualisieren" if service_exists() => install(),
        "aktualisieren" => Ok(()),
        "entfernen" => remove(),
        "dienst" => unsafe {
            let table = [
                SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(NAME.0 as *mut u16), lpServiceProc: Some(service_main) },
                SERVICE_TABLE_ENTRYW::default(),
            ];
            StartServiceCtrlDispatcherW(table.as_ptr()).map_err(|e| e.to_string())
        },
        _ => Err("Aufruf: synqx-kabel einrichten | aktualisieren | entfernen".into()),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            log(&format!("{command}: {e}"));
            eprintln!("{e}");
            1
        }
    }
}

// ----------------------------------------------------------------------------- Einrichten, Entfernen

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn manager(access: u32) -> Result<Sc> {
    unsafe { OpenSCManagerW(None, None, access).map(Sc) }
}

fn open_service(access: u32) -> Result<Sc> {
    unsafe {
        let m = manager(SC_MANAGER_CONNECT)?;
        OpenServiceW(m.0, NAME, access).map(Sc)
    }
}

fn service_exists() -> bool {
    open_service(SERVICE_QUERY_STATUS).is_ok()
}

/// Dienst anhalten und warten, bis er wirklich weg ist
fn stop_service() -> std::result::Result<(), String> {
    let Ok(s) = open_service(SERVICE_STOP | SERVICE_QUERY_STATUS) else { return Ok(()) };
    unsafe {
        let mut st = SERVICE_STATUS::default();
        let _ = ControlService(s.0, SERVICE_CONTROL_STOP, &mut st);
        if wait_for(60, || QueryServiceStatus(s.0, &mut st).is_ok() && st.dwCurrentState == SERVICE_STOPPED) {
            // der Prozess braucht danach noch einen Moment, bis die Datei frei ist
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        } else {
            Err("Der Dienst lässt sich nicht anhalten".into())
        }
    }
}

fn firewall(on: bool, own: &std::path::Path) {
    for name in [RULE_AIRPLAY, RULE_DHCP] {
        let _ = system_tool("netsh.exe").raw_arg(format!(r#"advfirewall firewall delete rule name="{name}""#)).status();
    }
    if !on {
        return;
    }
    // AirPlay-Dienst liegt neben dem Programm, mit dem SynqX diese Einrichtung gestartet hat
    if let Some(bridge) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("airplay-bridge.exe"))) {
        let rule = format!(
            r#"advfirewall firewall add rule name="{RULE_AIRPLAY}" dir=in action=allow program="{}" enable=yes profile=any remoteip={}"#,
            bridge.display(),
            netz::DEVICE
        );
        let _ = system_tool("netsh.exe").raw_arg(rule).status();
    }
    let rule = format!(
        r#"advfirewall firewall add rule name="{RULE_DHCP}" dir=in action=allow program="{}" enable=yes profile=any protocol=udp localport=67"#,
        own.display()
    );
    let _ = system_tool("netsh.exe").raw_arg(rule).status();
}

fn windows_11() -> bool {
    reg::text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|b| b.parse::<u32>().ok()).is_some_and(|b| b >= 22000)
}

fn install() -> std::result::Result<(), String> {
    if !windows_11() {
        return Err("Kabel ohne Hotspot braucht Windows 11".into());
    }
    let dir = home().ok_or("Ordner „Programme“ nicht gefunden")?;
    let exe = dir.join("synqx-kabel.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    stop_service()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if me != exe {
        if let Err(e) = std::fs::copy(&me, &exe) {
            // Update klappt nicht: dann wenigstens mit der bisherigen Fassung weitermachen
            if let Ok(s) = open_service(SERVICE_START) {
                let _ = unsafe { StartServiceW(s.0, None) };
            }
            return Err(format!("Kopieren: {e}"));
        }
    }
    firewall(true, &exe);
    set_state(State::Idle);
    let run = HSTRING::from(format!("\"{}\" dienst", exe.display()));
    unsafe {
        let m = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE).map_err(|e| e.to_string())?;
        let s = match OpenServiceW(m.0, NAME, SERVICE_ALL_ACCESS) {
            Ok(s) => Sc(s),
            Err(_) => Sc(CreateServiceW(
                m.0,
                NAME,
                w!("SynqX Kabel ohne Hotspot"),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                &run,
                None,
                None,
                None,
                None,
                None,
            )
            .map_err(|e| format!("Dienst anlegen: {e}"))?),
        };
        let mut text: Vec<u16> = "Verbindet iPad und iPhone ohne Persönlichen Hotspot per USB-Kabel mit SynqX. Ausschalten: SynqX, Einstellungen, Verbindung."
            .encode_utf16()
            .chain([0])
            .collect();
        let d = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
        let _ = ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DESCRIPTION, Some(&d as *const _ as *const _));
        restart_on_crash(&s);
        StartServiceW(s.0, None).map_err(|e| format!("Dienst starten: {e}"))?;
    }
    log("Kabel ohne Hotspot eingerichtet");
    Ok(())
}

/// Stürzt der Dienst ab, startet ihn Windows von selbst neu (nach 1, 5 und dann immer 30 s).
/// Sonst bliebe das Kabel ohne Hotspot bis zum nächsten Neustart des PCs aus.
fn restart_on_crash(s: &Sc) {
    let mut steps = [1_000u32, 5_000, 30_000].map(|ms| SC_ACTION { Type: SC_ACTION_RESTART, Delay: ms });
    let f = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 3600, // nach einer Stunde ohne Absturz wieder von vorne zählen
        cActions: steps.len() as u32,
        lpsaActions: steps.as_mut_ptr(),
        ..Default::default()
    };
    if let Err(e) = unsafe { ChangeServiceConfig2W(s.0, SERVICE_CONFIG_FAILURE_ACTIONS, Some(&f as *const _ as *const _)) } {
        log(&format!("Neustart nach Absturz nicht eingerichtet: {e}"));
    }
}

fn remove() -> std::result::Result<(), String> {
    stop_service()?;
    let clean = geraet::restore_all();
    firewall(false, &PathBuf::new());
    if let Ok(s) = open_service(0x10000 /* DELETE */) {
        unsafe { DeleteService(s.0).map_err(|e| format!("Dienst entfernen: {e}"))? };
    }
    if !clean {
        // Sicherung und Protokoll bleiben, damit ein zweiter Versuch möglich ist
        return Err("Nicht alles ließ sich zurücksetzen. Gerät abstecken und noch einmal versuchen".into());
    }
    reg::delete_tree(geraet::BASE);
    if let Some(dir) = home() {
        // nur die eigenen Dateien, den Ordner nur, wenn er danach leer ist
        for f in ["synqx-kabel.exe", "kabel.log", "kabel.alt.log"] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        let _ = std::fs::remove_dir(&dir);
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------- Dienst

fn report(state: SERVICE_STATUS_CURRENT_STATE) {
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_POWEREVENT } else { 0 },
        dwWaitHint: if state == SERVICE_STOP_PENDING { 45_000 } else { 0 },
        ..Default::default()
    };
    unsafe {
        let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(HANDLE_.load(Ordering::Relaxed) as *mut _), &s);
    }
}

unsafe extern "system" fn control(code: u32, event: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP.store(true, Ordering::Relaxed);
            report(SERVICE_STOP_PENDING);
        }
        SERVICE_CONTROL_POWEREVENT if event == PBT_APMSUSPEND => {
            // Im Standby verliert das Gerät meist den Strom und meldet sich danach wie frisch angesteckt
            geraet::reset_configs();
            log("PC geht in den Standby");
        }
        SERVICE_CONTROL_POWEREVENT if event == PBT_APMRESUMEAUTOMATIC => RESUMED.store(true, Ordering::Relaxed),
        SERVICE_CONTROL_POWEREVENT | SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    NO_ERROR.0
}

unsafe extern "system" fn service_main(_: u32, _: *mut PWSTR) {
    let Ok(h) = RegisterServiceCtrlHandlerExW(NAME, Some(control), None) else { return };
    HANDLE_.store(h.0 as isize, Ordering::Relaxed);
    // Absturz ins Protokoll (kommt mit in den Fehlerbericht)
    std::panic::set_hook(Box::new(|info| log(&format!("ABSTURZ: {info}"))));
    report(SERVICE_RUNNING);
    run();
    report(SERVICE_STOPPED);
}

/// Stehende Verbindung zu einem Gerät
struct Active {
    id: String,
    card: String,
    _dhcp: dhcp::Server,
}

/// Netzwerk zu einem angesteckten Gerät herstellen
fn connect(id: &str, tries: u32) -> std::result::Result<Active, String> {
    geraet::switch(id, tries)?;
    let mut card = None;
    let mut prepared = None;
    geraet::wait_card(id, |guids| {
        let found = netz::cards().into_iter().find(|c| guids.contains(&c.guid));
        if let Some(c) = found.as_ref().filter(|c| c.index != 0 && prepared != Some(c.index)) {
            // so früh wie möglich, damit die Adresse gleich nach dem Setzen gilt
            if netz::skip_address_check(c.index) {
                prepared = Some(c.index);
            }
        }
        card = found.filter(|c| c.up);
        card.is_some()
    });
    let Some(card) = card else {
        if !stopped() {
            log(&geraet::describe(id));
        }
        return Err("Die USB-Netzwerkkarte des Geräts bekommt keine Verbindung".into());
    };
    if prepared != Some(card.index) {
        netz::skip_address_check(card.index);
    }
    netz::set_address(&card)?;
    // Falls Windows die neue Adresse doch erst auf Doppelte prüft, lässt sie sich so lange noch nicht benutzen (10049)
    let mut server = Err("nicht gestartet".to_string());
    wait_for(12, || {
        server = dhcp::Server::start(netz::PC, netz::DEVICE, card.mac.clone(), log).map_err(|e| format!("DHCP-Dienst: {e}"));
        server.is_ok()
    });
    let server = server?;
    Ok(Active { id: id.to_string(), card: card.guid, _dhcp: server })
}

fn alive(a: &Active) -> bool {
    netz::cards().iter().any(|c| c.guid == a.card && c.up && c.ips.contains(&netz::PC))
}

/// So oft wird nachgesehen, ob ein Gerät an- oder abgesteckt wurde
const LOOK: Duration = Duration::from_millis(250);

/// Läuft über das Gerät schon der Persönliche Hotspot? Dann nichts umstellen, der Weg ist gleich gut.
fn has_hotspot(id: &str) -> bool {
    let guids = geraet::net_guid(id, false);
    !guids.is_empty() && netz::cards().iter().any(|c| c.up && guids.contains(&c.guid))
}

fn run() {
    log(&format!("Dienst gestartet, Version {}", env!("CARGO_PKG_VERSION")));
    let mut active: Option<Active> = None;
    // Fehlversuche je Gerät; ab 3 bis zum Abziehen in Ruhe lassen
    let mut failed: Vec<(String, u32)> = Vec::new();
    let mut hotspot: HashSet<String> = HashSet::new();
    let mut state = State::Idle;
    set_state(state);
    // Angesteckte Geräte: seit wann da (für die Zeitangabe im Protokoll)
    let mut since: Vec<(String, Instant)> = Vec::new();
    let mut checked = Instant::now();
    if geraet::present().is_empty() {
        geraet::reset_configs();
    }
    while !stopped() {
        if RESUMED.swap(false, Ordering::Relaxed) {
            log("PC ist aus dem Standby aufgewacht");
            // was vorher nicht klappte, bekommt neue Versuche
            failed.clear();
            since.clear();
            if let Some(a) = &active {
                // Hat das Gerät den Standby mit Strom überstanden, ist die Karte gleich wieder da
                if wait_for(3, || !geraet::present().contains(&a.id) || alive(a)) && alive(a) {
                    log("Verbindung übers Kabel hat den Standby überstanden");
                    geraet::keep_config(&a.id);
                } else {
                    log("Verbindung übers Kabel hat den Standby nicht überstanden, stelle sie neu her");
                    active = None;
                }
            }
        }
        let present = geraet::present();
        if let Some(a) = &active {
            if !present.contains(&a.id) {
                log("Kabel abgezogen");
                active = None;
                geraet::reset_configs();
            } else if checked.elapsed() >= Duration::from_secs(1) {
                checked = Instant::now();
                if !alive(a) {
                    log("Verbindung übers Kabel weg, stelle sie neu her");
                    active = None;
                }
            }
        }
        since.retain(|(id, _)| present.contains(id));
        for id in &present {
            if !since.iter().any(|(s, _)| s == id) {
                since.push((id.clone(), Instant::now()));
            }
        }
        failed.retain(|(id, _)| present.contains(id));
        hotspot.retain(|id| present.contains(id));
        let mut now = if active.is_some() { State::Ready } else { State::Idle };
        if active.is_none() {
            for id in &present {
                let tries = failed.iter().find(|(f, _)| f == id).map_or(0, |(_, n)| *n);
                if tries >= 3 {
                    now = State::Failed;
                    continue;
                }
                if has_hotspot(id) {
                    if hotspot.insert(id.clone()) {
                        log(&format!("{}: Persönlicher Hotspot läuft, nichts umzustellen", geraet::name(id)));
                    }
                    continue;
                }
                if state != State::Working {
                    state = State::Working;
                    set_state(state);
                }
                if tries == 0 {
                    log(&format!("{} am Kabel, stelle Verbindung her", geraet::name(id)));
                    // frisch angesteckt: Windows erst fertig einrichten lassen. Ein schon umgestelltes Gerät
                    // ist meist viel früher so weit, ein neues bekommt die volle Zeit
                    geraet::wait_settled(id, Duration::from_secs(2));
                }
                match connect(id, tries) {
                    Ok(a) => {
                        let secs = since.iter().find(|(s, _)| s == id).map_or(0.0, |(_, t)| t.elapsed().as_secs_f32());
                        log(&format!("Netzwerk übers Kabel steht ({secs:.1} s nach dem Anstecken)"));
                        checked = Instant::now();
                        failed.retain(|(f, _)| f != id);
                        active = Some(a);
                        now = State::Ready;
                        break;
                    }
                    Err(_) if stopped() => break,
                    Err(e) => {
                        log(&format!("Versuch {} von 3: {e}", tries + 1));
                        now = State::Working;
                        match failed.iter_mut().find(|(f, _)| f == id) {
                            Some((_, n)) => *n += 1,
                            None => failed.push((id.clone(), 1)),
                        }
                        geraet::pause(Duration::from_secs(if tries == 0 { 1 } else { 3 }));
                        // meldet sich nach einem Neustart eventuell erst wieder an, das ist kein Abziehen
                        wait_for(8, || geraet::present().contains(id));
                    }
                }
            }
        }
        if now != state {
            state = now;
            set_state(state);
        }
        geraet::pause(LOOK);
    }
    drop(active);
    // das nächste Anstecken soll auch ohne diesen Dienst normal klappen
    geraet::reset_configs();
    set_state(State::Idle);
    log("Dienst beendet");
}
