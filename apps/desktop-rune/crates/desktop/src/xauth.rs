//! Keeps two X11 connections that open together from corrupting memory at launch.

/// Fills libXau's buffer for the path of `~/.Xauthority` while there is only one thread.
///
/// Every `xcb_connect` asks `XauFileName` for that path. It keeps it in a static buffer, which it
/// frees, allocates and writes with no lock when the path does not fit yet. Rune connects from its
/// GPU thread and the main thread at the same moment, so one could write into what the other had
/// just freed. Once the buffer is large enough it is never replaced.
pub fn prepare() {
    // SAFETY: both names end in NUL, and `XauFileName` is `char *XauFileName(void)`. The library
    // is never closed, so libxcb gets this same copy with its buffer filled.
    unsafe {
        let library = libc::dlopen(c"libXau.so.6".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if library.is_null() {
            return;
        }
        let file_name = libc::dlsym(library, c"XauFileName".as_ptr());
        if !file_name.is_null() {
            let file_name: unsafe extern "C" fn() -> *mut libc::c_char =
                std::mem::transmute(file_name);
            file_name();
        }
    }
}
