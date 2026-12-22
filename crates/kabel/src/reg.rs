//! Kleine Hülle um die Windows-Registrierung (alles unter HKEY_LOCAL_MACHINE)

use windows::core::{Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::Registry::*;

/// Wert mit Typ, so wie er in der Registrierung steht (zum Sichern und Zurückschreiben)
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub kind: REG_VALUE_TYPE,
    pub data: Vec<u8>,
}

fn bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

impl Value {
    pub fn dword(v: u32) -> Self {
        Self { kind: REG_DWORD, data: v.to_le_bytes().to_vec() }
    }
    pub fn text(s: &str) -> Self {
        Self { kind: REG_SZ, data: bytes(s) }
    }
    pub fn multi(list: &[String]) -> Self {
        let mut data: Vec<u8> = list.iter().flat_map(|s| bytes(s)).collect();
        data.extend([0, 0]);
        Self { kind: REG_MULTI_SZ, data }
    }
    pub fn binary(b: &[u8]) -> Self {
        Self { kind: REG_BINARY, data: b.to_vec() }
    }
    /// Texte eines REG_SZ oder REG_MULTI_SZ
    pub fn strings(&self) -> Vec<String> {
        let w: Vec<u16> = self.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        w.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(path: &str, access: REG_SAM_FLAGS) -> Result<Key> {
    let mut k = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, access, &mut k).ok()? };
    Ok(Key(k))
}

pub fn exists(path: &str) -> bool {
    open(path, KEY_READ).is_ok()
}

pub fn get(path: &str, name: &str) -> Option<Value> {
    let k = open(path, KEY_READ).ok()?;
    let name = HSTRING::from(name);
    unsafe {
        let (mut kind, mut len) = (REG_VALUE_TYPE::default(), 0u32);
        RegQueryValueExW(k.0, &name, None, Some(&mut kind), None, Some(&mut len)).ok().ok()?;
        let mut data = vec![0u8; len as usize];
        RegQueryValueExW(k.0, &name, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut len)).ok().ok()?;
        data.truncate(len as usize);
        Some(Value { kind, data })
    }
}

pub fn text(path: &str, name: &str) -> Option<String> {
    get(path, name)?.strings().into_iter().next()
}

/// Wert setzen; None löscht ihn. Legt den Schlüssel bei Bedarf an.
pub fn set(path: &str, name: &str, v: Option<&Value>) -> Result<()> {
    let name = HSTRING::from(name);
    unsafe {
        let Some(v) = v else {
            let Ok(k) = open(path, KEY_SET_VALUE) else { return Ok(()) };
            let r = RegDeleteValueW(k.0, &name);
            return if r == ERROR_FILE_NOT_FOUND { Ok(()) } else { r.ok() };
        };
        let mut k = HKEY::default();
        RegCreateKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut k, None).ok()?;
        let k = Key(k);
        RegSetValueExW(k.0, &name, None, v.kind, Some(&v.data)).ok()
    }
}

pub fn subkeys(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(k) = open(path, KEY_READ) else { return out };
    loop {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let r = unsafe { RegEnumKeyExW(k.0, out.len() as u32, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if r == ERROR_NO_MORE_ITEMS || r.is_err() {
            return out;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
}

pub fn delete_tree(path: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(path));
    }
}
