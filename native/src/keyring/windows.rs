//! DPAPI: Windows seals a few bytes for the user who is logged in, with
//! keys that hang on their password and never leave the system. It keeps
//! nothing, so the entry a file names is the sealed key itself.

#![allow(unsafe_code)]

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::w;
use zeroize::{Zeroize, Zeroizing};

use super::{Key, Ring, Why, hex};

/// The longest sealed key taken out of a file. (One is some 200 bytes.)
const MAX: usize = 1024;

pub struct Dpapi;

impl Ring for Dpapi {
    /// It keeps nothing, so there is nothing it could forget: that a later
    /// run opens it is enough.
    fn since(&self) -> Option<String> {
        static RUN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        RUN.get_or_init(|| Some(format!("run:{}", hex(super::random::<16>().ok()?.as_ref()))))
            .clone()
    }

    fn service(&self) -> &'static str {
        "dpapi"
    }

    fn keep(&self, key: &Key, _ask: bool) -> Result<String, Why> {
        let sealed = through(key.as_ref(), true).ok_or(Why::None)?;
        (sealed.len() <= MAX)
            .then(|| hex(&sealed))
            .ok_or(Why::Wrong)
    }

    fn find(&self, entry: &str, _ask: bool) -> Result<Key, Why> {
        let digits = entry.as_bytes();
        if !digits.len().is_multiple_of(2) || digits.len() > 2 * MAX {
            return Err(Why::Wrong);
        }
        let sealed: Option<Vec<u8>> = digits
            .chunks(2)
            .map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok())
            .collect();
        // Another user's, another computer's, or a password that was reset.
        let plain = sealed
            .and_then(|sealed| through(&sealed, false))
            .ok_or(Why::Wrong)?;
        let mut key = Key::default();
        if plain.len() != key.len() {
            return Err(Why::Wrong);
        }
        key.copy_from_slice(&plain);
        Ok(key)
    }
}

/// `data` sealed, or opened. Never with a window of its own.
fn through(data: &[u8], seal: bool) -> Option<Zeroizing<Vec<u8>>> {
    let mut data = Zeroizing::new(data.to_vec());
    let given = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).ok()?,
        pbData: data.as_mut_ptr(),
    };
    let mut made = CRYPT_INTEGER_BLOB::default();
    let quiet = CRYPTPROTECT_UI_FORBIDDEN;
    // SAFETY: `given` points to `data`, which lives past the call and is
    // only read; `made` is filled in by the system.
    let done = unsafe {
        if seal {
            CryptProtectData(&given, w!("Schatter"), None, None, None, quiet, &mut made)
        } else {
            CryptUnprotectData(&given, None, None, None, None, quiet, &mut made)
        }
    };
    if let Err(e) = done {
        log::info!("DPAPI: {e}");
        return None;
    }
    if made.pbData.is_null() {
        return None;
    }
    // SAFETY: the system says there are `cbData` bytes there, which are
    // ours until they are given back, once, below.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(made.pbData, made.cbData as usize);
        let out = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(Some(HLOCAL(made.pbData.cast())));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_sealed_for_this_user_and_opens_again() {
        let key: Key = Zeroizing::new([7; 32]);
        let entry = Dpapi.keep(&key, false).unwrap();
        assert!(!entry.contains(&"07".repeat(8)), "sealed");
        assert_eq!(Dpapi.find(&entry, false).as_deref(), Ok(&[7; 32]));
        // In a file, as it is kept there.
        let own = schatter_core::Identity::generate("Mo").unwrap();
        let file = own.sealed(Dpapi.service(), &entry, &key).unwrap();
        let read = schatter_core::IdentityFile::read(&file).unwrap();
        let schatter_core::IdentityFile::Locked(read) = read else {
            panic!("{file}");
        };
        assert_eq!(read.keyring(), Some(("dpapi", entry.as_str())));
        // What was not sealed here does not open.
        let mut other = entry.clone().into_bytes();
        let at = other.len() / 2;
        other[at] = if other[at] == b'0' { b'1' } else { b'0' };
        let other = String::from_utf8(other).unwrap();
        for bad in [other.as_str(), "", "0", "zz", "00", &"ab".repeat(4000)] {
            assert_eq!(Dpapi.find(bad, false).err(), Some(Why::Wrong));
        }
    }
}
