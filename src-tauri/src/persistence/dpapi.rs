#[cfg(target_os = "windows")]
use anyhow::anyhow;
use anyhow::Result;

pub trait DpapiAdapter: Send + Sync {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, encrypted: &[u8]) -> Result<Vec<u8>>;
}

pub struct SystemDpapiAdapter;

#[cfg(target_os = "windows")]
impl DpapiAdapter for SystemDpapiAdapter {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plain.len()).map_err(|_| anyhow!("Payload too large for DPAPI"))?,
            pbData: plain.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // SAFETY: Valid in_blob points to immutable slice for synchronous duration of call; out_blob freed via LocalFree.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pbData.is_null() {
            return Err(anyhow!("Windows DPAPI CryptProtectData failed."));
        }

        // SAFETY: out_blob.pbData points to cbData initialized bytes allocated by DPAPI.
        let result = unsafe {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec()
        };
        unsafe {
            LocalFree(out_blob.pbData as _);
        }
        Ok(result)
    }

    fn unprotect(&self, encrypted: &[u8]) -> Result<Vec<u8>> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(encrypted.len())
                .map_err(|_| anyhow!("Encrypted payload too large for DPAPI"))?,
            pbData: encrypted.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // SAFETY: Valid input blob for synchronous call; output buffer freed via LocalFree.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pbData.is_null() {
            return Err(anyhow!("Windows DPAPI CryptUnprotectData failed."));
        }

        let result = unsafe {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec()
        };
        unsafe {
            LocalFree(out_blob.pbData as _);
        }
        Ok(result)
    }
}

#[cfg(not(target_os = "windows"))]
impl DpapiAdapter for SystemDpapiAdapter {
    fn protect(&self, _plain: &[u8]) -> Result<Vec<u8>> {
        anyhow::bail!("Windows DPAPI is unavailable on this platform.")
    }

    fn unprotect(&self, _encrypted: &[u8]) -> Result<Vec<u8>> {
        anyhow::bail!("Windows DPAPI is unavailable on this platform.")
    }
}
