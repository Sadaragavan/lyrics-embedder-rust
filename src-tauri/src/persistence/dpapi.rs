use std::path::Path;

#[cfg(target_os = "windows")]
use anyhow::anyhow;
use anyhow::Result;

pub trait DpapiAdapter: Send + Sync {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, encrypted: &[u8]) -> Result<Vec<u8>>;
}

/// Platform-backed protector for secrets, drafts, and layer-role metadata.
///
/// - Windows: user-scoped DPAPI (`CryptProtectData` / `CryptUnprotectData`).
/// - macOS / Linux: AES-256-GCM authenticated encryption using a random key
///   stored in a `0600` key file inside the app's user-data directory.
pub struct SystemDpapiAdapter {
    #[cfg(not(target_os = "windows"))]
    key_path: std::path::PathBuf,
}

impl SystemDpapiAdapter {
    pub fn new(user_data_dir: &Path) -> Self {
        #[cfg(target_os = "windows")]
        {
            let _ = user_data_dir;
            Self {}
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self {
                key_path: user_data_dir.join("local-encryption.key"),
            }
        }
    }
}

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
mod non_windows {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::Path;
    use std::sync::Mutex;

    use anyhow::{anyhow, bail, Context, Result};
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
    use ring::rand::{SecureRandom, SystemRandom};

    use super::{DpapiAdapter, SystemDpapiAdapter};

    const PAYLOAD_MAGIC: &[u8; 8] = b"LE4GCM01";
    const KEY_LEN: usize = 32;
    const TAG_LEN: usize = 16;
    static KEY_FILE_LOCK: Mutex<()> = Mutex::new(());

    fn read_key_file(path: &Path) -> std::io::Result<Vec<u8>> {
        let bytes = std::fs::read(path)?;
        if bytes.len() != KEY_LEN {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Local encryption key has an invalid length.",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(path) {
                if meta.permissions().mode() & 0o077 != 0 {
                    let _ = std::fs::set_permissions(
                        path,
                        std::fs::Permissions::from_mode(0o600),
                    );
                }
            }
        }
        Ok(bytes)
    }

    fn create_key_file(path: &Path, key: &[u8]) -> std::io::Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let tmp_path = parent.join(format!(
            ".local-encryption.key.{}.tmp",
            uuid::Uuid::new_v4()
        ));

        // Write the complete key to a private temp file, then hard-link it into
        // place so a crash or concurrent launch never exposes a partial key.
        let result = (|| -> std::io::Result<()> {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);

            let mut file = options.open(&tmp_path)?;
            file.write_all(key)?;
            file.sync_all()?;
            drop(file);
            #[cfg(unix)]
            std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600))?;
            std::fs::hard_link(&tmp_path, path)
        })();
        let _ = std::fs::remove_file(&tmp_path);
        result
    }

    fn load_or_create_key(path: &Path) -> Result<Vec<u8>> {
        let _guard = KEY_FILE_LOCK
            .lock()
            .map_err(|_| anyhow!("Local encryption key lock is poisoned."))?;
        match read_key_file(path) {
            Ok(key) => Ok(key),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .with_context(|| "Failed creating local key directory.")?;
                }
                let rng = SystemRandom::new();
                let mut key = [0u8; KEY_LEN];
                rng.fill(&mut key)
                    .map_err(|_| anyhow!("Failed generating a local encryption key."))?;
                match create_key_file(path, &key) {
                    Ok(()) => Ok(key.to_vec()),
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        read_key_file(path).with_context(|| "Failed reading local encryption key.")
                    }
                    Err(err) => Err(err).with_context(|| "Failed writing local encryption key."),
                }
            }
            Err(err) => Err(err).with_context(|| "Failed reading local encryption key."),
        }
    }

    fn load_key(path: &Path) -> Result<Vec<u8>> {
        let _guard = KEY_FILE_LOCK
            .lock()
            .map_err(|_| anyhow!("Local encryption key lock is poisoned."))?;
        read_key_file(path).with_context(|| "Failed reading local encryption key.")
    }

    fn make_key(key_bytes: &[u8]) -> Result<LessSafeKey> {
        let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
            .map_err(|_| anyhow!("Invalid local encryption key."))?;
        Ok(LessSafeKey::new(unbound))
    }

    impl DpapiAdapter for SystemDpapiAdapter {
        fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
            let key_bytes = load_or_create_key(&self.key_path)?;
            let key = make_key(&key_bytes)?;
            let rng = SystemRandom::new();
            let mut nonce_bytes = [0u8; NONCE_LEN];
            rng.fill(&mut nonce_bytes)
                .map_err(|_| anyhow!("Failed generating an encryption nonce."))?;
            let nonce = Nonce::assume_unique_for_key(nonce_bytes);
            let mut ciphertext = plain.to_vec();
            let tag = key
                .seal_in_place_separate_tag(nonce, Aad::empty(), &mut ciphertext)
                .map_err(|_| anyhow!("Failed encrypting payload."))?;

            let mut out =
                Vec::with_capacity(PAYLOAD_MAGIC.len() + NONCE_LEN + ciphertext.len() + TAG_LEN);
            out.extend_from_slice(PAYLOAD_MAGIC);
            out.extend_from_slice(&nonce_bytes);
            out.extend_from_slice(&ciphertext);
            out.extend_from_slice(tag.as_ref());
            Ok(out)
        }

        fn unprotect(&self, encrypted: &[u8]) -> Result<Vec<u8>> {
            let header_len = PAYLOAD_MAGIC.len() + NONCE_LEN;
            if encrypted.len() < header_len + TAG_LEN || !encrypted.starts_with(PAYLOAD_MAGIC) {
                bail!("Encrypted payload has an invalid format.");
            }
            let key_bytes = load_key(&self.key_path)?;
            let key = make_key(&key_bytes)?;
            let nonce_bytes: [u8; NONCE_LEN] = encrypted[PAYLOAD_MAGIC.len()..header_len]
                .try_into()
                .map_err(|_| anyhow!("Encrypted payload has an invalid nonce."))?;
            let nonce = Nonce::assume_unique_for_key(nonce_bytes);
            let mut plain = encrypted[header_len..].to_vec();
            let opened = key
                .open_in_place(nonce, Aad::empty(), &mut plain)
                .map_err(|_| anyhow!("Encrypted payload authentication failed."))?;
            Ok(opened.to_vec())
        }
    }
}
