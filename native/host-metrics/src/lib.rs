//! Host readings shared by `t3-resource-monitor` and `t3-machine-agent`.
//!
//! Readers return `None` when the platform does not expose a value, so callers can
//! report it as unknown instead of zero.

pub mod linux;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn truncate_utf8(mut value: String, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value;
    }
    let mut boundary = max_bytes;
    while !value.is_char_boundary(boundary) {
        boundary = boundary.saturating_sub(1);
    }
    value.truncate(boundary);
    value
}

/// macOS `kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning, 4 critical.
// A syscall, not a spawned `sysctl`: under memory pressure a new process may not start at all.
#[cfg(target_os = "macos")]
pub fn memory_pressure_level() -> Option<u32> {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }
    let mut level: c_int = 0;
    let mut size = std::mem::size_of::<c_int>();
    // SAFETY: the name is NUL-terminated and `level` is an int buffer of `size` bytes.
    let status = unsafe {
        sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut level).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && level > 0).then_some(level as u32)
}

#[cfg(not(target_os = "macos"))]
pub fn memory_pressure_level() -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_on_a_char_boundary() {
        assert_eq!(truncate_utf8("héllo".to_string(), 2), "h");
        assert_eq!(truncate_utf8("hello".to_string(), 10), "hello");
    }

    #[test]
    fn reads_the_memory_pressure_level_only_on_macos() {
        let level = memory_pressure_level();
        if cfg!(target_os = "macos") {
            assert!(matches!(level, Some(1 | 2 | 4)));
        } else {
            assert_eq!(level, None);
        }
    }
}
