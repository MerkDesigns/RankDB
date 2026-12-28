//! Closes the gap in `tauri-plugin-single-instance` that let two copies run at once (seen
//! 2026-11-30: Explorer started two in the same millisecond). The plugin's second copy finds the
//! first by its lock, then hands over to the first one's hidden window and quits; but when that
//! window doesn't exist yet, because the first copy is starting at the very same moment, the
//! plugin just carries on and a second RankDB opens the same database.
//!
//! So before Tauri starts, every copy takes its own lock, held for its whole life. A copy that
//! finds it taken waits until the other one is either up (its window exists: the plugin then
//! forwards and quits, as designed) or gone (the lock comes free: this copy starts normally). It
//! never waits forever: after 10 s it quits rather than risk a second copy.

#[cfg(windows)]
pub fn wait_for_running_copy(identifier: &str) {
    use std::time::{Duration, Instant};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    const GIVE_UP: Duration = Duration::from_secs(10);
    const POLL_MS: u32 = 50;

    let lock = HSTRING::from(format!("{identifier}-launch"));
    let Ok(handle) = (unsafe { CreateMutexW(None, true, &lock) }) else { return };
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        // The first copy: the handle stays open (and owned) until the process ends.
        return;
    }
    // The plugin's hidden window (platform_impl/windows.rs: "{id}-sic" / "{id}-siw").
    let class = HSTRING::from(format!("{identifier}-sic"));
    let title = HSTRING::from(format!("{identifier}-siw"));
    let started = Instant::now();
    while started.elapsed() < GIVE_UP {
        let wait = unsafe { WaitForSingleObject(handle, POLL_MS) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            // The other copy has ended; this one is now the only one and keeps the lock.
            return;
        }
        if unsafe { FindWindowW(&class, &title) }.is_ok_and(|window| !window.is_invalid()) {
            // Up and running: the plugin hands this start over to it and quits.
            return;
        }
    }
    std::process::exit(0);
}

#[cfg(not(windows))]
pub fn wait_for_running_copy(_identifier: &str) {}
