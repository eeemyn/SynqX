//! iPad/iPhone am USB: finden, umstellen, umschalten und wieder zurücksetzen.
//!
//! Umgestellt wird je Gerät (vorher gesichert unter HKLM\SOFTWARE\SynqX\Kabel\Geraete):
//!   - Apples Filter „AppleLowerFilter“ abhängen, er legt sonst die USB-Konfiguration fest
//!   - „EnumeratorClass“, damit Windows die Netzwerkkarte des Geräts als ein Teil erkennt
//!   - USB-Konfiguration (OriginalConfigurationValue / AltConfigurationValue)
//!   - der Fototeil (MI_00) bekommt WinUSB von Windows, darüber geht die Anfrage zum Umschalten

use std::time::Duration;

use windows::core::{Error, GUID, HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Usb::*;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::*;

use crate::dienst::{log, stopped, system_tool, wait_for};
use crate::reg::{self, Value};

pub const BASE: &str = r"SOFTWARE\SynqX\Kabel";
const DEVICES: &str = r"SOFTWARE\SynqX\Kabel\Geraete";
const ENUM: &str = r"SYSTEM\CurrentControlSet\Enum";
const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class";
/// Eigene Kennung, unter der WinUSB den Fototeil anbietet
const GUID_TEXT: &str = "{4B1D6F0C-7C0E-4E63-9B1C-5A3C1D0F7E21}";
const GUID_WINUSB: GUID = GUID::from_u128(0x4B1D6F0C_7C0E_4E63_9B1C_5A3C1D0F7E21);
/// Gesicherter Wert war gar nicht vorhanden
const MISSING: &str = " fehlte";

/// USB-Konfiguration im Ausgangszustand (Fotos und Daten) und mit Netzwerkkarte
const CONFIG_PLAIN: (u32, u32) = (2, 0);
const CONFIG_NET: (u32, u32) = (4, 2);

/// Hauptgerät von iPad (12AB) oder iPhone (12A8), nicht seine Teile (`…&MI_00\…`)
pub fn is_device(id: &str) -> bool {
    let id = id.to_ascii_uppercase();
    [r"USB\VID_05AC&PID_12AB\", r"USB\VID_05AC&PID_12A8\"].iter().any(|p| id.strip_prefix(p).is_some_and(|s| !s.is_empty() && !s.contains(['&', '\\'])))
}

/// Name fürs Protokoll (ohne Seriennummer)
pub fn name(id: &str) -> &'static str {
    if id.to_ascii_uppercase().contains("PID_12AB") { "iPad" } else { "iPhone" }
}

fn enum_key(id: &str) -> String {
    format!(r"{ENUM}\{id}")
}
fn params_key(id: &str) -> String {
    format!(r"{ENUM}\{id}\Device Parameters")
}
/// Einstellungen des Treibers, der am Gerät hängt
pub fn driver_key(id: &str) -> Option<String> {
    reg::text(&enum_key(id), "Driver").map(|d| format!(r"{CLASS}\{d}"))
}

/// Angesteckte iPads und iPhones
pub fn present() -> Vec<String> {
    let filter = windows::core::w!("USB");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_ID_List_SizeW(&mut len, filter, flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize + 1024];
        if CM_Get_Device_ID_ListW(filter, &mut buf, flags) != CR_SUCCESS {
            return Vec::new();
        }
        buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).filter(|s| is_device(s)).collect()
    }
}

fn node(id: &str) -> Option<u32> {
    let mut n = 0u32;
    (unsafe { CM_Locate_DevNodeW(&mut n, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(n)
}

/// Läuft das Gerät (gestartet, kein Problem)?
fn running(id: &str) -> bool {
    let Some(n) = node(id) else { return false };
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
    let r = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, n, 0) };
    r == CR_SUCCESS && status.0 & DN_STARTED.0 != 0 && status.0 & DN_HAS_PROBLEM.0 == 0
}

/// Teile des Geräts (`USB\VID_05AC&PID_12AB&…&MI_00\…`)
pub fn parts(id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(n) = node(id) else { return out };
    unsafe {
        let mut child = 0u32;
        let mut r = CM_Get_Child(&mut child, n, 0);
        while r == CR_SUCCESS && out.len() < 32 {
            let mut buf = [0u16; 260];
            if CM_Get_Device_IDW(child, &mut buf, 0) == CR_SUCCESS {
                let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                out.push(String::from_utf16_lossy(&buf[..end]));
            }
            let mut next = 0u32;
            r = CM_Get_Sibling(&mut next, child, 0);
            child = next;
        }
    }
    out
}

fn photo_part(id: &str) -> Option<String> {
    parts(id).into_iter().find(|p| p.to_ascii_uppercase().contains(r"MI_00\"))
}

fn pnputil(args: &[&str]) {
    let _ = system_tool("pnputil.exe").args(args).status();
}

fn restart(id: &str) -> Result<(), String> {
    pnputil(&["/restart-device", id]);
    if wait_for(20, || running(id)) {
        return Ok(());
    }
    if stopped() {
        return Err("beendet".into());
    }
    log("Gerät startet nicht von selbst, schalte es einmal aus und an");
    pnputil(&["/disable-device", id]);
    wait_for(3, || false);
    // auf jeden Fall wieder einschalten, auch wenn der Dienst gerade beendet wird
    pnputil(&["/enable-device", id]);
    if wait_for(25, || running(id)) { Ok(()) } else { Err("Gerät startet nicht".into()) }
}

// ------------------------------------------------------------------------------------- Sicherung

fn backup_key(id: &str) -> String {
    format!(r"{DEVICES}\{}", id.replace('\\', "#"))
}

/// Alle Werte, die umgestellt werden: (Schlüssel, Name)
fn touched(id: &str, class: &str) -> [(String, &'static str); 4] {
    [
        (enum_key(id), "LowerFilters"),
        (params_key(id), "OriginalConfigurationValue"),
        (params_key(id), "AltConfigurationValue"),
        (class.to_string(), "EnumeratorClass"),
    ]
}

fn backup(id: &str, class: &str) -> Result<(), String> {
    let b = backup_key(id);
    if reg::get(&b, "Fertig").is_some() {
        return Ok(());
    }
    let e = |e: Error| format!("Sicherung: {e}");
    reg::set(&b, "Geraet", Some(&Value::text(id))).map_err(e)?;
    reg::set(&b, "Klasse", Some(&Value::text(class))).map_err(e)?;
    for (key, name) in touched(id, class) {
        match reg::get(&key, name) {
            Some(v) => reg::set(&b, name, Some(&v)).map_err(e)?,
            None => reg::set(&b, &format!("{name}{MISSING}"), Some(&Value::dword(1))).map_err(e)?,
        }
    }
    // zuletzt: erst damit gilt die Sicherung als vollständig
    reg::set(&b, "Fertig", Some(&Value::dword(1))).map_err(e)?;
    log("Bisherige Werte des Geräts gesichert");
    Ok(())
}

/// Ein Gerät (auch ein gerade nicht angestecktes) in den Zustand vor SynqX zurücksetzen
fn restore(backup: &str) -> bool {
    let b = format!(r"{DEVICES}\{backup}");
    let (Some(id), Some(class)) = (reg::text(&b, "Geraet"), reg::text(&b, "Klasse")) else { return true };
    let mut ok = true;
    if reg::get(&b, "Fertig").is_some() && reg::exists(&enum_key(&id)) {
        for (key, name) in touched(&id, &class) {
            let old = reg::get(&b, name);
            if old.is_none() && reg::get(&b, &format!("{name}{MISSING}")).is_none() {
                continue;
            }
            if let Err(e) = reg::set(&key, name, old.as_ref()) {
                log(&format!("{name} ließ sich nicht zurücksetzen: {e}"));
                ok = false;
            }
        }
    }
    ok &= release_photo_parts(&id);
    if ok {
        reg::delete_tree(&b);
    }
    if node(&id).is_some() {
        let _ = restart(&id);
    }
    log(&format!("{} {}", name(&id), if ok { "zurückgesetzt" } else { "nicht vollständig zurückgesetzt" }));
    ok
}

/// Alle Geräte zurücksetzen, true = nichts übrig
pub fn restore_all() -> bool {
    let mut ok = true;
    for b in reg::subkeys(DEVICES) {
        ok &= restore(&b);
    }
    pnputil(&["/scan-devices"]);
    ok
}

/// USB-Konfiguration aller umgestellten Geräte auf den Ausgangszustand stellen. Sie gilt ab dem nächsten
/// Anstecken: Ein frisch angestecktes Gerät kennt die Konfiguration mit Netzwerkkarte noch nicht.
pub fn reset_configs() {
    for b in reg::subkeys(DEVICES) {
        if let Some(id) = reg::text(&format!(r"{DEVICES}\{b}"), "Geraet") {
            let _ = set_config(&id, CONFIG_PLAIN);
        }
    }
}

fn config(id: &str) -> Option<(u32, u32)> {
    let n = |name| reg::get(&params_key(id), name).and_then(|v| Some(u32::from_le_bytes(v.data.get(..4)?.try_into().ok()?)));
    Some((n("OriginalConfigurationValue")?, n("AltConfigurationValue")?))
}

fn set_config(id: &str, (index, alt): (u32, u32)) -> Result<(), String> {
    if !reg::exists(&enum_key(id)) {
        return Ok(());
    }
    let k = params_key(id);
    reg::set(&k, "OriginalConfigurationValue", Some(&Value::dword(index)))
        .and_then(|_| reg::set(&k, "AltConfigurationValue", Some(&Value::dword(alt))))
        .map_err(|e| format!("USB-Konfiguration: {e}"))
}

// ------------------------------------------------------------------------------- WinUSB am Fototeil

/// Fertige Geräteliste mit genau einem Gerät
struct InfoSet(HDEVINFO);
impl Drop for InfoSet {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

unsafe fn open_info(id: &str) -> Result<(InfoSet, SP_DEVINFO_DATA), String> {
    let set = InfoSet(SetupDiCreateDeviceInfoList(None, None).map_err(|e| format!("Geräteliste: {e}"))?);
    let mut dev = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
    SetupDiOpenDeviceInfoW(set.0, &HSTRING::from(id), None, 0, Some(&mut dev)).map_err(|e| format!("Gerät öffnen: {e}"))?;
    Ok((set, dev))
}

/// Den WinUSB-Treiber von Windows zuordnen, wie „Treiber aus einer Liste auswählen“ im Geräte-Manager:
/// erst den bisherigen Treiber lösen, dann „WinUsb Device“ aus winusb.inf wählen.
unsafe fn assign_winusb(part: &str) -> Result<(), String> {
    {
        let (set, dev) = open_info(part)?;
        DiInstallDevice(None, set.0, &dev, None, DIIDFLAG_INSTALLNULLDRIVER, None).map_err(|e| format!("Treiber lösen: {e}"))?;
    }
    let (set, mut dev) = open_info(part)?;
    SetupDiSetSelectedDevice(set.0, &dev).map_err(|e| format!("Gerät wählen: {e}"))?;
    let mut p = SP_DEVINSTALL_PARAMS_W { cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32, ..Default::default() };
    SetupDiGetDeviceInstallParamsW(set.0, Some(&dev), &mut p).map_err(|e| format!("Einstellungen lesen: {e}"))?;
    p.Flags |= DI_ENUMSINGLEINF;
    p.FlagsEx |= DI_FLAGSEX_ALLOWEXCLUDEDDRVS;
    p.DriverPath = [0; 260];
    for (d, c) in p.DriverPath.iter_mut().zip("winusb.inf".encode_utf16()) {
        *d = c;
    }
    SetupDiSetDeviceInstallParamsW(set.0, Some(&dev), &p).map_err(|e| format!("Einstellungen setzen: {e}"))?;
    SetupDiBuildDriverInfoList(set.0, Some(&mut dev), SPDIT_CLASSDRIVER).map_err(|e| format!("Treiberliste: {e}"))?;
    let mut i = 0;
    let mut drv = loop {
        let mut d = SP_DRVINFO_DATA_V2_W { cbSize: size_of::<SP_DRVINFO_DATA_V2_W>() as u32, ..Default::default() };
        SetupDiEnumDriverInfoW(set.0, Some(&dev), SPDIT_CLASSDRIVER, i, &mut d).map_err(|e| format!("WinUSB nicht gefunden: {e}"))?;
        if String::from_utf16_lossy(&d.Description).to_ascii_lowercase().contains("winusb") {
            break d;
        }
        i += 1;
    };
    SetupDiSetSelectedDriverW(set.0, Some(&mut dev), Some(&mut drv)).map_err(|e| format!("Treiber wählen: {e}"))?;
    DiInstallDevice(None, set.0, &dev, Some(&drv), DIINSTALLDEVICE_FLAGS(0), None).map_err(|e| format!("Installation: {e}"))
}

fn is_winusb(part: &str) -> bool {
    reg::text(&enum_key(part), "Service").is_some_and(|s| s.eq_ignore_ascii_case("WINUSB"))
        && reg::get(&params_key(part), "DeviceInterfaceGUIDs").is_some_and(|v| v.strings().iter().any(|g| g.eq_ignore_ascii_case(GUID_TEXT)))
}

fn setup_photo_part(id: &str) -> Result<(), String> {
    if !wait_for(15, || photo_part(id).is_some()) {
        return Err("Fototeil des Geräts nicht gefunden (Gerät entsperren)".into());
    }
    let part = photo_part(id).ok_or("Fototeil verschwunden")?;
    if is_winusb(&part) {
        return Ok(());
    }
    unsafe { assign_winusb(&part)? };
    reg::set(&params_key(&part), "DeviceInterfaceGUIDs", Some(&Value::multi(&[GUID_TEXT.into()]))).map_err(|e| format!("WinUSB-Zugang: {e}"))?;
    pnputil(&["/enable-device", &part]);
    pnputil(&["/restart-device", &part]);
    wait_for(10, || running(&part));
    log("WinUSB von Windows am Fototeil eingerichtet");
    Ok(())
}

/// Fototeile abmelden, an denen WinUSB (oder nach einem Abbruch gar kein Treiber) hängt. Windows richtet dort
/// beim nächsten Anstecken wieder den normalen Fotoimport ein.
fn release_photo_parts(id: &str) -> bool {
    let hw = id.split('\\').nth(1).unwrap_or_default().to_ascii_uppercase();
    let mut ok = !hw.is_empty();
    for key in reg::subkeys(&format!(r"{ENUM}\USB")) {
        let k = key.to_ascii_uppercase();
        if hw.is_empty() || !k.starts_with(&hw) || !k.ends_with("MI_00") {
            continue;
        }
        for inst in reg::subkeys(&format!(r"{ENUM}\USB\{key}")) {
            let part = format!(r"USB\{key}\{inst}");
            if reg::text(&enum_key(&part), "Service").is_some() && !is_winusb(&part) {
                continue;
            }
            pnputil(&["/remove-device", &part]);
            if reg::exists(&enum_key(&part)) {
                log("Fototeil ließ sich nicht abmelden");
                ok = false;
            }
        }
    }
    ok
}

// ------------------------------------------------------------------------------------- Umschalten

/// Anfrage an das Gerät schicken, Antwort zurück
fn ask(id: &str, request: u8, index: u16, len: usize) -> Result<Vec<u8>, String> {
    let part = photo_part(id).ok_or("Fototeil fehlt")?;
    let part = HSTRING::from(part);
    unsafe {
        let mut len16 = 0u32;
        let r = CM_Get_Device_Interface_List_SizeW(&mut len16, &GUID_WINUSB, &part, CM_GET_DEVICE_INTERFACE_LIST_PRESENT);
        if r != CR_SUCCESS || len16 < 2 {
            return Err("kein WinUSB-Zugang".into());
        }
        let mut path = vec![0u16; len16 as usize + 1];
        if CM_Get_Device_Interface_ListW(&GUID_WINUSB, &part, &mut path, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return Err("kein WinUSB-Zugang".into());
        }
        struct File(HANDLE);
        impl Drop for File {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        struct Usb(WINUSB_INTERFACE_HANDLE);
        impl Drop for Usb {
            fn drop(&mut self) {
                unsafe {
                    let _ = WinUsb_Free(self.0);
                }
            }
        }
        let access = GENERIC_READ.0 | GENERIC_WRITE.0;
        let file = File(
            CreateFileW(PCWSTR(path.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None)
                .map_err(|e| format!("Öffnen: {e}"))?,
        );
        let mut h = WINUSB_INTERFACE_HANDLE::default();
        WinUsb_Initialize(file.0, &mut h).map_err(|e| format!("WinUSB: {e}"))?;
        let usb = Usb(h);
        let mut buf = vec![0u8; len];
        let mut got = 0u32;
        // 0xC0: herstellereigene Anfrage an das Gerät, Antwort zum PC
        let setup = WINUSB_SETUP_PACKET { RequestType: 0xC0, Request: request, Value: 0, Index: index, Length: len as u16 };
        WinUsb_ControlTransfer(usb.0, setup, Some(&mut buf), Some(&mut got), None).map_err(|e| format!("Anfrage: {e}"))?;
        buf.truncate(got as usize);
        Ok(buf)
    }
}

/// USB-Modus lesen: beginnt mit 3 (Ausgangszustand) oder 5 (mit Netzwerkkarte)
fn mode(id: &str, secs: u32) -> Result<u8, String> {
    let mut last = Err("keine Antwort".to_string());
    wait_for(secs, || {
        last = ask(id, 0x45, 0, 4).and_then(|r| r.first().copied().ok_or("leere Antwort".into()));
        last.is_ok()
    });
    last
}

/// Netzwerkkarte des Geräts (Kennung wie bei GetAdaptersAddresses), `ncm`: die umgeschaltete,
/// sonst die des Persönlichen Hotspots
pub fn net_guid(id: &str, ncm: bool) -> Vec<String> {
    parts(id)
        .iter()
        .filter(|p| p.to_ascii_uppercase().contains("CDC_0D") == ncm)
        .filter_map(|p| reg::text(&driver_key(p)?, "NetCfgInstanceId"))
        .map(|g| g.to_uppercase())
        .collect()
}

/// Gerät umstellen (beim ersten Mal) und auf die Netzwerkkarte umschalten. `again`: der letzte Versuch
/// ging schief, darum das Gerät auf jeden Fall neu starten.
pub fn switch(id: &str, again: bool) -> Result<(), String> {
    let class = driver_key(id).ok_or("Windows richtet das Gerät noch ein")?;
    backup(id, &class)?;
    let e = |e: Error| format!("Umstellen: {e}");
    let mut changed = again;

    let enumerator = Value::binary(&[2, 0, 0]);
    if reg::get(&class, "EnumeratorClass").as_ref() != Some(&enumerator) {
        reg::set(&class, "EnumeratorClass", Some(&enumerator)).map_err(e)?;
        changed = true;
    }
    // hängt nach einem Update von Apples Treiber eventuell wieder dran
    let lower = reg::get(&enum_key(id), "LowerFilters").map(|v| v.strings()).unwrap_or_default();
    if lower.iter().any(|f| f.eq_ignore_ascii_case("AppleLowerFilter")) {
        let rest: Vec<String> = lower.into_iter().filter(|f| !f.eq_ignore_ascii_case("AppleLowerFilter")).collect();
        reg::set(&enum_key(id), "LowerFilters", (!rest.is_empty()).then(|| Value::multi(&rest)).as_ref()).map_err(e)?;
        changed = true;
    }
    let switched = !changed && mode(id, 2).is_ok_and(|m| m == 5);
    if !switched && (changed || config(id) != Some(CONFIG_PLAIN)) {
        // das Gerät nimmt die Umschaltung nur in der Ausgangs-Konfiguration an
        set_config(id, CONFIG_PLAIN)?;
        restart(id)?;
        wait_for(2, || false);
    }
    setup_photo_part(id)?;
    let now = mode(id, 12)?;
    set_config(id, CONFIG_NET)?;
    if now == 5 {
        // schon umgeschaltet (bleibt so bis zum Abziehen): nur Windows muss es neu einlesen
        if net_guid(id, true).is_empty() || again {
            restart(id)?;
        }
        return Ok(());
    }
    match ask(id, 0x52, 3, 1)?.as_slice() {
        [0] => {
            log("Umgeschaltet, Gerät meldet sich mit Netzwerkkarte neu an");
            Ok(())
        }
        r => Err(format!("Gerät hat die Umschaltung abgelehnt ({r:?})")),
    }
}

/// Kurz warten, dabei auf das Beenden des Dienstes achten
pub fn pause(d: Duration) {
    let end = std::time::Instant::now() + d;
    while !stopped() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
}
