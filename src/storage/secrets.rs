//! Windows DPAPI, scoped to the signed-in account. No machine-wide fallback.
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

pub(super) const PREFIX: &str = "dpapi:v1:";

fn transform(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(|_| "Chave muito longa.")?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // Both APIs read the input synchronously. The returned buffer belongs to
    // LocalAlloc and must be copied before releasing it with LocalFree.
    unsafe {
        let ok = if protect {
            CryptProtectData(&data, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&data, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(format!("Erro ao acessar as chaves com esta conta do Windows. {}", std::io::Error::last_os_error()));
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

pub(super) fn protect(key: &str) -> Result<String, String> {
    use std::fmt::Write;
    let mut stored = String::from(PREFIX);
    for byte in transform(key.as_bytes(), true)? {
        write!(stored, "{byte:02x}").unwrap();
    }
    Ok(stored)
}

pub(super) fn unlock(hex: &str) -> Result<String, String> {
    if hex.is_empty() || hex.len() % 2 != 0 || !hex.is_ascii() {
        return Err("Chave protegida inválida.".into());
    }
    let data = (0..hex.len()).step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i+2], 16).map_err(|_| "Chave protegida inválida."))
        .collect::<Result<Vec<_>, _>>()?;
    String::from_utf8(transform(&data, false)?).map_err(|_| "Chave inválida.".into())
}
