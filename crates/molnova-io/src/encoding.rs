//! Multi-encoding text decoder (UTF-16LE/BE BOM → UTF-8 BOM → UTF-8 → GBK).
//!
//! Zero external crate dependencies: on Windows, GBK (CP936) is decoded natively via Win32
//! `MultiByteToWideChar`; on other platforms, non-UTF-8 bytes fall back gracefully to lossy UTF-8.

/// Decode raw text bytes trying UTF-16LE BOM, UTF-16BE BOM, UTF-8 BOM, UTF-8, then GBK.
pub fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], false);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], true);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let slice = &bytes[3..];
        if let Ok(s) = std::str::from_utf8(slice) {
            return s.to_string();
        }
        return decode_gbk_or_lossy(slice);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    decode_gbk_or_lossy(bytes)
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> String {
    let (chunks, _rem) = bytes.as_chunks::<2>();
    let mut units = Vec::with_capacity(chunks.len());
    for &c in chunks {
        let u = if big_endian {
            u16::from_be_bytes(c)
        } else {
            u16::from_le_bytes(c)
        };
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

#[cfg(target_os = "windows")]
fn decode_gbk_or_lossy(bytes: &[u8]) -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(
            code_page: u32,
            dw_flags: u32,
            lp_multi_byte_str: *const u8,
            cb_multi_byte: i32,
            lp_wide_char_str: *mut u16,
            cch_wide_char: i32,
        ) -> i32;
    }

    const CP_GBK: u32 = 936;
    const MB_ERR_INVALID_CHARS: u32 = 0x0000_0008;

    let Ok(len) = i32::try_from(bytes.len()) else {
        return String::from_utf8_lossy(bytes).into_owned();
    };
    if len == 0 {
        return String::new();
    }
    let needed = unsafe {
        MultiByteToWideChar(
            CP_GBK,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len,
            std::ptr::null_mut(),
            0,
        )
    };
    if needed <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; needed as usize];
    let written = unsafe {
        MultiByteToWideChar(
            CP_GBK,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len,
            wide.as_mut_ptr(),
            needed,
        )
    };
    if written <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    String::from_utf16_lossy(&wide[..written as usize])
}

#[cfg(not(target_os = "windows"))]
fn decode_gbk_or_lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf16le_utf16be_utf8_bom_and_plain() {
        let sample = "HETATM 1 C";
        let mut le = vec![0xFFu8, 0xFE];
        for u in sample.encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_text_bytes(&le), sample);

        let mut be = vec![0xFEu8, 0xFF];
        for u in sample.encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(decode_text_bytes(&be), sample);

        let mut bom = vec![0xEFu8, 0xBB, 0xBF];
        bom.extend_from_slice(sample.as_bytes());
        assert_eq!(decode_text_bytes(&bom), sample);
        assert_eq!(decode_text_bytes(sample.as_bytes()), sample);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn decodes_gbk_bytes_on_windows() {
        // "分子" in GBK: 0xB7 0xD6 0xD7 0xD3
        let gbk = [0xB7u8, 0xD6, 0xD7, 0xD3];
        assert_eq!(decode_text_bytes(&gbk), "分子");
    }
}
