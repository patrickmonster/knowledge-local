//! DPAPI의 사용자 범위로 앱의 로컬 HTTP 인증 키를 저장한다.
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

pub fn transform(input: &[u8], encrypt: bool) -> anyhow::Result<Vec<u8>> {
    let source = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut dest = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // Windows는 호출 중에만 입력 바이트를 참조한다. 반환된 버퍼를 복사한 뒤 LocalFree로 해제한다.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &source,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dest,
            )
        } else {
            CryptUnprotectData(
                &source,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dest,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        anyhow::ensure!(!dest.pbData.is_null(), "DPAPI 결과가 비어 있습니다");
        let output = std::slice::from_raw_parts(dest.pbData, dest.cbData as usize).to_owned();
        LocalFree(dest.pbData.cast());
        Ok(output)
    }
}

#[test]
fn key_roundtrip() {
    let bytes = b"sample";
    let encrypted = transform(bytes, true).unwrap();
    assert_ne!(encrypted, bytes);
    assert_eq!(transform(&encrypted, false).unwrap(), bytes);
}
