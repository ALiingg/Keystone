use anyhow::{Context, Result};
use base64::Engine;

const APP_ENTROPY: &[u8] = b"keystone-vault-dpapi-v1";

/// Encrypt sensitive bytes using Windows DPAPI (CurrentUser scope).
/// The ciphertext is base64-encoded for SQLite TEXT storage.
#[cfg(windows)]
pub fn protect_string(plaintext: &str) -> Result<String> {
    use std::ptr;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let mut data_in = plaintext.as_bytes().to_vec();
    let mut entropy = APP_ENTROPY.to_vec();

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: data_in.len() as u32,
        pbData: data_in.as_mut_ptr(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    unsafe {
        CryptProtectData(
            &in_blob,
            windows::core::PCWSTR::null(),
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .context("Windows DPAPI CryptProtectData failed")?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encoded = base64::engine::general_purpose::STANDARD.encode(slice);
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
        Ok(format!("dpapi:{encoded}"))
    }
}

/// Decrypt a DPAPI-protected string produced by [`protect_string`].
#[cfg(windows)]
pub fn unprotect_string(ciphertext: &str) -> Result<String> {
    use std::ptr;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let raw_b64 = ciphertext
        .strip_prefix("dpapi:")
        .context("Unsupported secret envelope format (missing dpapi: prefix)")?;
    let mut encrypted = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .context("Invalid base64 in DPAPI ciphertext")?;
    let mut entropy = APP_ENTROPY.to_vec();

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: encrypted.len() as u32,
        pbData: encrypted.as_mut_ptr(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .context("Windows DPAPI CryptUnprotectData failed")?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let text = String::from_utf8(slice.to_vec())
            .context("Decrypted secret is not valid UTF-8")?;
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
        Ok(text)
    }
}

#[cfg(not(windows))]
pub fn protect_string(plaintext: &str) -> Result<String> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(plaintext.as_bytes());
    Ok(format!("plain_b64:{encoded}"))
}

#[cfg(not(windows))]
pub fn unprotect_string(ciphertext: &str) -> Result<String> {
    let raw_b64 = ciphertext
        .strip_prefix("plain_b64:")
        .context("Unsupported secret envelope format")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(raw_b64)?;
    Ok(String::from_utf8(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_works() {
        let sample = "S3cr3t!P@ssw0rd#中文测试";
        let enc = protect_string(sample).expect("protect");
        assert!(!enc.contains(sample));
        let dec = unprotect_string(&enc).expect("unprotect");
        assert_eq!(dec, sample);
    }
}
