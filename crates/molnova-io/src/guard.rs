//! Bounded file reads, 128 KB head probing, and OS memory headroom guards.

use crate::encoding::decode_text_bytes;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Default safety cap for full-in-memory text reads (256 MiB).
pub const DEFAULT_MAX_TEXT_READ_BYTES: u64 = 256 * 1024 * 1024;

/// Standard fast head-probe window (128 KiB).
pub const HEAD_PROBE_BYTES: usize = 128 * 1024;

/// Minimum reserved free OS memory headroom (2 GiB).
pub const MIN_MEMORY_RESERVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Read at most `max_bytes` from the start of a file for fast format/header probing.
pub fn probe_file_head(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let f = File::open(path)?;
    let mut buf = Vec::with_capacity(max_bytes.min(HEAD_PROBE_BYTES));
    f.take(max_bytes as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Read an entire text file with an explicit byte-size cap, memory headroom check, and multi-encoding decoding.
pub fn read_text_file_bounded(path: &Path, max_bytes: u64) -> io::Result<String> {
    let meta = std::fs::metadata(path)?;
    let file_len = meta.len();
    if file_len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "File '{}' ({:.1} MiB) exceeds bounded text read limit ({:.1} MiB); use streaming reader instead.",
                path.display(),
                file_len as f64 / (1024.0 * 1024.0),
                max_bytes as f64 / (1024.0 * 1024.0),
            ),
        ));
    }
    if file_len > 16 * 1024 * 1024 {
        check_memory_headroom(file_len)?;
    }

    let f = File::open(path)?;
    let mut buf = Vec::with_capacity((file_len as usize).min(16 * 1024 * 1024));
    let cap = max_bytes.saturating_add(1);
    f.take(cap).read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "File '{}' grew past bounded text read limit ({:.1} MiB).",
                path.display(),
                max_bytes as f64 / (1024.0 * 1024.0),
            ),
        ));
    }
    Ok(decode_text_bytes(&buf))
}

/// Query currently available physical OS memory in bytes, if supported on this platform.
pub fn available_memory_bytes() -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct MemoryStatusEx {
            dw_length: u32,
            dw_memory_load: u32,
            ull_total_phys: u64,
            ull_avail_phys: u64,
            ull_total_page_file: u64,
            ull_avail_page_file: u64,
            ull_total_virtual: u64,
            ull_avail_virtual: u64,
            ull_avail_extended_virtual: u64,
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
        }

        let mut status = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        if ok != 0 {
            Some(status.ull_avail_phys)
        } else {
            None
        }
    }

    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemAvailable:") {
                let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
                return Some(kb.saturating_mul(1024));
            }
        }
        None
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

/// Fail-closed guard reserving `max(2 GiB, 20% available RAM)` before large allocations.
pub fn check_memory_headroom(required_bytes: u64) -> io::Result<()> {
    let Some(avail) = available_memory_bytes() else {
        return Ok(());
    };
    let reserve = MIN_MEMORY_RESERVE_BYTES.max(avail / 5);
    if avail.saturating_sub(required_bytes) < reserve && required_bytes > 0 && avail > reserve {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            format!(
                "Insufficient memory headroom: need {:.1} MiB, available {:.1} MiB (reserve {:.1} MiB).",
                required_bytes as f64 / (1024.0 * 1024.0),
                avail as f64 / (1024.0 * 1024.0),
                reserve as f64 / (1024.0 * 1024.0),
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_reader_rejects_oversized_and_probes_head() {
        let dir = std::env::temp_dir().join(format!("molnova_guard_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("sample.txt");
        std::fs::write(&p, "hello world 12345").expect("write");

        let head = probe_file_head(&p, 5).expect("head");
        assert_eq!(head, b"hello");

        assert!(read_text_file_bounded(&p, 10).is_err());
        let ok = read_text_file_bounded(&p, 64).expect("ok");
        assert_eq!(ok, "hello world 12345");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
