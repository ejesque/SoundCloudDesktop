//! Hardware-bound Windows DPAPI encrypted vault for sensitive user data
//! (OAuth tokens, VLESS/Proxy subscriptions, server credentials, and settings).
//!
//! Uses official Microsoft Windows `CryptProtectData` / `CryptUnprotectData`
//! combined with machine-specific hardware entropy (SHA-256 of Windows `MachineGuid`,
//! hardware profile GUID, CPU/motherboard identifiers, and system volume serial).
//! Files encrypted on one PC cannot be decrypted on another PC or Windows user profile.

use anyhow::{Result, anyhow};
use sha2::{Digest, Sha256};

const VAULT_MAGIC: &[u8; 4] = b"SCV1";
const ENTROPY_DOMAIN: &[u8] = b"SoundCloudDesktop::HWID-DPAPI-v1";
const LEGACY_ENTROPY_DOMAIN: &[u8] = b"SoundCloudNative::HWID-DPAPI-v1";

/// Computes a deterministic 32-byte hardware-bound entropy digest for this machine.
pub fn hardware_entropy() -> [u8; 32] {
    hardware_entropy_for_domain(ENTROPY_DOMAIN)
}

fn hardware_entropy_for_domain(domain: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);

    #[cfg(windows)]
    {
        if let Some(guid) = read_hklm_string(
            "SOFTWARE\\Microsoft\\Cryptography",
            "MachineGuid",
        ) {
            hasher.update(b"|mg:");
            hasher.update(guid.as_bytes());
        }
        if let Some(hw) = read_hklm_string(
            "SYSTEM\\CurrentControlSet\\Control\\IDConfigDB\\Hardware Profiles\\0001",
            "HwProfileGuid",
        ) {
            hasher.update(b"|hw:");
            hasher.update(hw.as_bytes());
        }
        if let Some(cpu) = read_hklm_string(
            "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0",
            "ProcessorNameString",
        ) {
            hasher.update(b"|cpu:");
            hasher.update(cpu.as_bytes());
        }
        if let Some(board) = read_hklm_string(
            "HARDWARE\\DESCRIPTION\\System\\BIOS",
            "BaseBoardProduct",
        ) {
            hasher.update(b"|bb:");
            hasher.update(board.as_bytes());
        }
        if let Some(serial) = system_volume_serial() {
            hasher.update(b"|vol:");
            hasher.update(serial.to_le_bytes());
        }
    }

    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Encrypts `plaintext` bound strictly to the current Windows user and this PC's hardware entropy.
pub fn encrypt_for_this_pc(plaintext: &[u8]) -> Result<Vec<u8>> {
    let entropy = hardware_entropy();
    encrypt_with_entropy(plaintext, &entropy)
}

/// Decrypts a `SCV1` vault blob created on this Windows user and PC.
/// Falls back to legacy entropy domain seamlessly when migrating from earlier vault versions.
/// Returns `Err` if the blob is tampered with or was created on another PC/user.
pub fn decrypt_for_this_pc(blob: &[u8]) -> Result<Vec<u8>> {
    let entropy = hardware_entropy();
    match decrypt_with_entropy(blob, &entropy) {
        Ok(plain) => Ok(plain),
        Err(primary_err) => {
            let legacy = hardware_entropy_for_domain(LEGACY_ENTROPY_DOMAIN);
            decrypt_with_entropy(blob, &legacy).map_err(|_| primary_err)
        }
    }
}

/// Encrypts `plaintext` with Windows DPAPI + explicit `entropy`.
pub fn encrypt_with_entropy(plaintext: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
        };
        use windows_sys::Win32::Foundation::LocalFree;

        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plaintext.len())
                .map_err(|_| anyhow!("Vault payload too large"))?,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(entropy.len())
                .map_err(|_| anyhow!("Entropy buffer too large"))?,
            pbData: entropy.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };

        // SAFETY: All pointers remain valid for the duration of CryptProtectData;
        // output buffer allocated by DPAPI is copied and freed via LocalFree.
        let ok = unsafe {
            CryptProtectData(
                &mut in_blob,
                std::ptr::null(),
                &mut entropy_blob,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pbData.is_null() {
            return Err(anyhow!(
                "Windows DPAPI CryptProtectData failed: {}",
                std::io::Error::last_os_error()
            ));
        }

        let mut sealed = Vec::with_capacity(VAULT_MAGIC.len() + out_blob.cbData as usize);
        sealed.extend_from_slice(VAULT_MAGIC);
        // SAFETY: out_blob.pbData points to out_blob.cbData valid bytes allocated by DPAPI.
        let slice =
            unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
        sealed.extend_from_slice(slice);
        // SAFETY: out_blob.pbData was allocated by CryptProtectData and must be freed with LocalFree.
        unsafe {
            LocalFree(out_blob.pbData as *mut _);
        }
        Ok(sealed)
    }
    #[cfg(not(windows))]
    {
        let _ = entropy;
        Err(anyhow!("Windows DPAPI vault is only supported on Windows"))
    }
}

/// Decrypts a `SCV1` blob with Windows DPAPI + explicit `entropy`.
pub fn decrypt_with_entropy(blob: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < VAULT_MAGIC.len() || &blob[..VAULT_MAGIC.len()] != VAULT_MAGIC {
        return Err(anyhow!("Invalid encrypted vault header"));
    }
    let payload = &blob[VAULT_MAGIC.len()..];

    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
        };
        use windows_sys::Win32::Foundation::LocalFree;

        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(payload.len())
                .map_err(|_| anyhow!("Vault blob too large"))?,
            pbData: payload.as_ptr() as *mut u8,
        };
        let mut entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(entropy.len())
                .map_err(|_| anyhow!("Entropy buffer too large"))?,
            pbData: entropy.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };

        // SAFETY: All input blobs remain valid during CryptUnprotectData; output buffer is
        // copied, zeroized, and freed with LocalFree.
        let ok = unsafe {
            CryptUnprotectData(
                &mut in_blob,
                std::ptr::null_mut(),
                &mut entropy_blob,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pbData.is_null() {
            return Err(anyhow!(
                "Windows DPAPI CryptUnprotectData failed (data bound to another PC or user): {}",
                std::io::Error::last_os_error()
            ));
        }

        // SAFETY: out_blob.pbData holds out_blob.cbData valid decrypted bytes.
        let plain_slice =
            unsafe { std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize) };
        let plaintext = plain_slice.to_vec();
        // Scrub DPAPI heap buffer before releasing it.
        for b in plain_slice.iter_mut() {
            *b = 0;
        }
        // SAFETY: out_blob.pbData was allocated by CryptUnprotectData and must be freed with LocalFree.
        unsafe {
            LocalFree(out_blob.pbData as *mut _);
        }
        Ok(plaintext)
    }
    #[cfg(not(windows))]
    {
        let _ = (payload, entropy);
        Err(anyhow!("Windows DPAPI vault is only supported on Windows"))
    }
}

#[cfg(windows)]
fn read_hklm_string(subkey: &str, value_name: &str) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    let subkey_w: Vec<u16> = OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let val_w: Vec<u16> = OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut byte_len: u32 = 0;
    // SAFETY: Querying required buffer size for a null-terminated UTF-16 registry string.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            val_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS || byte_len == 0 || byte_len > 4096 {
        return None;
    }

    let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            val_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let nul_pos = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..nul_pos]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(windows)]
fn system_volume_serial() -> Option<u32> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;

    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let root = if drive.ends_with('\\') {
        drive
    } else {
        format!("{}\\", drive)
    };
    let root_w: Vec<u16> = OsStr::new(&root)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut serial: u32 = 0;
    // SAFETY: Passing valid null-terminated root path and output u32 pointer.
    let ok = unsafe {
        GetVolumeInformationW(
            root_w.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 && serial != 0 {
        Some(serial)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_hardware_vault_roundtrips_and_hides_plaintext() {
        let secret = br#"{"oauth_token":"2-999999-secret-token","vless":"vless://uuid@1.2.3.4:443"}"#;
        let sealed = encrypt_for_this_pc(secret).expect("DPAPI encrypt should succeed");
        assert!(sealed.starts_with(VAULT_MAGIC));
        assert!(sealed.len() > secret.len());
        // Ciphertext must never contain plaintext secrets
        assert!(!sealed.windows(12).any(|w| w == b"secret-token"));
        assert!(!sealed.windows(8).any(|w| w == b"vless://"));

        let restored = decrypt_for_this_pc(&sealed).expect("DPAPI decrypt on same PC should succeed");
        assert_eq!(restored, secret);
    }

    #[test]
    fn dpapi_vault_rejects_different_hardware_fingerprint() {
        let secret = b"super-secret-vless-and-oauth-payload";
        let pc_a = [0x11u8; 32];
        let pc_b = [0x22u8; 32];
        let sealed = encrypt_with_entropy(secret, &pc_a).expect("encrypt on PC A");
        assert!(
            decrypt_with_entropy(&sealed, &pc_b).is_err(),
            "vault copied to another PC with different HWID must fail to decrypt"
        );
        assert_eq!(
            decrypt_with_entropy(&sealed, &pc_a).expect("decrypt on PC A"),
            secret
        );
    }
}
