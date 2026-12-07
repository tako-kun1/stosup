use std::path::PathBuf;

use anyhow::{anyhow, Result};
#[cfg(target_os = "windows")]
use base64::engine::general_purpose::STANDARD as BASE64;
#[cfg(target_os = "windows")]
use base64::Engine;

const DPAPI_PREFIX: &str = "dpapi:v1:";

/// 秘密情報（OAuth トークン・シークレット・OBS パスワード等）を Windows DPAPI で
/// 現在の OS ユーザーアカウントに紐づけて暗号化する。
pub fn protect_secret(plaintext: &str) -> Result<String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    if plaintext.starts_with(DPAPI_PREFIX) {
        return Ok(plaintext.to_string());
    }
    #[cfg(target_os = "windows")]
    {
        let encrypted = dpapi_protect(plaintext.as_bytes())?;
        Ok(format!("{}{}", DPAPI_PREFIX, BASE64.encode(encrypted)))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(plaintext.to_string())
    }
}

/// DB から読み込んだ秘密情報を復号する。
/// 既存バージョンで平文保存されていた値（`dpapi:v1:` なし）も透過的に読み取れる。
pub fn unprotect_secret(stored: &str) -> Result<String> {
    if stored.is_empty() {
        return Ok(String::new());
    }
    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        // 既存平文データとの後方互換を維持
        return Ok(stored.to_string());
    };
    #[cfg(target_os = "windows")]
    {
        let raw = BASE64
            .decode(b64.trim())
            .map_err(|e| anyhow!("DPAPI データの Base64 デコードに失敗しました: {e}"))?;
        let plain = dpapi_unprotect(&raw)?;
        String::from_utf8(plain)
            .map_err(|e| anyhow!("復号した秘密情報が有効な UTF-8 ではありません: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = b64;
        Err(anyhow!("この OS では DPAPI 保護データを復号できません"))
    }
}

/// Windows システムディレクトリ配下の標準実行ファイル絶対パスを返す（PATH/CWD ハイジャック防止）
#[cfg(target_os = "windows")]
pub fn windows_system32_exe(exe_name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(exe_name)
}

#[cfg(target_os = "windows")]
pub fn windows_system_root_exe(exe_name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(exe_name)
}

#[cfg(target_os = "windows")]
fn dpapi_protect(data: &[u8]) -> Result<Vec<u8>> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if data.len() > u32::MAX as usize {
        return Err(anyhow!("DPAPI 暗号化対象データが大きすぎます"));
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(anyhow!("Windows DPAPI による秘密情報の暗号化に失敗しました"));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let result = slice.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(result)
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if data.len() > u32::MAX as usize {
        return Err(anyhow!("DPAPI 復号対象データが大きすぎます"));
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(anyhow!("Windows DPAPI による秘密情報の復号に失敗しました"));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let result = slice.to_vec();
    unsafe {
        // 解放前に復号済み平文をゼロクリアしヒープ上の残留を防ぐ
        for i in 0..output.cbData as usize {
            ptr::write_volatile(output.pbData.add(i), 0u8);
        }
        LocalFree(output.pbData as _);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protect_and_unprotect_secret_roundtrip_and_plaintext_compat() {
        let original = "ya29.super_secret_oauth_token_12345";
        let protected = protect_secret(original).unwrap();
        #[cfg(target_os = "windows")]
        {
            assert!(protected.starts_with(DPAPI_PREFIX));
            assert!(!protected.contains(original));
        }
        assert_eq!(unprotect_secret(&protected).unwrap(), original);
        // 既存平文データも透過的に読めること
        assert_eq!(unprotect_secret("legacy-plain-secret").unwrap(), "legacy-plain-secret");
        assert_eq!(protect_secret("").unwrap(), "");
        assert_eq!(unprotect_secret("").unwrap(), "");
    }
}
