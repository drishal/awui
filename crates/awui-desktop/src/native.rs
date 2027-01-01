//! The few things only the operating system can answer or do for the window, kept here because the client itself forbids
//! `unsafe`. Everywhere but Windows they are what the client already did: nothing, or a question to `date`.

/// awui's name for itself to Windows: the installer's shortcut carries the same one, so the taskbar keeps one button
/// and a notification's click opens the app.
pub const APP_ID: &str = "awui.desktop";

/// The first call in `main`, before any other thread: the names and the console a Windows program is not given.
pub fn prepare() {
    awui_core::platform::adopt_home();
    awui_core::platform::adopt_user_programs();
    #[cfg(windows)]
    windows::prepare();
}

/// Let the window that is already open take the front from this launch.
pub fn let_others_come_forward() {
    #[cfg(windows)]
    windows::let_others_come_forward();
}

/// The size to open at: the one asked for, or what the screen has room for.
pub fn window_size(wanted: (f32, f32)) -> (f32, f32) {
    #[cfg(windows)]
    if let Some(room) = windows::room() { return fitting(wanted, room); }
    wanted
}

/// Give the window awui's icon and bring it wholly onto the screen once it exists.
pub fn settle_window() {
    #[cfg(windows)]
    windows::settle_window();
}

/// What fits, leaving room for a title bar and a little air.
#[cfg(any(windows, test))]
fn fitting(wanted: (f32, f32), room: (f32, f32)) -> (f32, f32) {
    (wanted.0.min((room.0 - 32.0).max(480.0)), wanted.1.min((room.1 - 64.0).max(360.0)))
}

/// Where a window of this size starts so that it ends on the screen; one larger than the screen keeps its top left corner.
#[cfg(any(windows, test))]
fn on_screen(start: i32, size: i32, screen: (i32, i32)) -> i32 {
    start.min(screen.1 - size).max(screen.0)
}

/// This computer's offset from UTC now, in seconds; zero when it will not say.
pub fn utc_offset_secs() -> i64 {
    #[cfg(windows)]
    return windows::utc_offset_secs();
    #[cfg(not(windows))]
    std::process::Command::new("date").arg("+%z").output().ok().and_then(|out| parse_offset(String::from_utf8_lossy(&out.stdout).trim())).unwrap_or(0)
}

/// `date +%z`'s `+0530`.
#[cfg(any(not(windows), test))]
fn parse_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    let (hours, minutes) = (digits.get(0..2)?.parse::<i64>().ok()?, digits.get(2..4)?.parse::<i64>().ok()?);
    Some(sign * (hours * 3600 + minutes * 60))
}

#[cfg(windows)]
mod windows {
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GCLP_HICON, GCLP_HICONSM, GetClassNameW, GetSystemMetrics, GetWindowRect,
        GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, IMAGE_ICON, IsWindowVisible, IsZoomed, LoadImageW, SM_CXICON, SM_CXSMICON, SPI_GETWORKAREA,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetClassLongPtrW, SetWindowPos, SystemParametersInfoW, WM_SETICON,
    };

    fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

    pub(super) fn prepare() {
        // A windowed program starts without a console. Run from one with arguments (`--version`, `--tree`), it answers there.
        if std::env::args().len() > 1 {
            // SAFETY: no pointers; without a parent console it only reports failure.
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        }
        let id = wide(super::APP_ID);
        // SAFETY: a NUL-terminated string that outlives the call.
        unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
        // Notifications are shown under this name even when awui was unpacked by hand and has no shortcut.
        let (key, name, value) = (wide(&format!("Software\\Classes\\AppUserModelId\\{}", super::APP_ID)), wide("DisplayName"), wide("awui"));
        // SAFETY: three NUL-terminated strings, and the value's own length in bytes.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
    }

    // SAFETY: no pointers; it only widens who may take the foreground next.
    pub(super) fn let_others_come_forward() { unsafe { AllowSetForegroundWindow(ASFW_ANY) }; }

    /// The main screen without its taskbar, in the units a window's size is asked for.
    pub(super) fn room() -> Option<(f32, f32)> {
        let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: SPI_GETWORKAREA writes one RECT.
        if unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) } == 0 { return None; }
        // SAFETY: takes and keeps nothing.
        let scale = unsafe { GetDpiForSystem() }.max(96) as f32 / 96.0;
        Some(((area.right - area.left) as f32 / scale, (area.bottom - area.top) as f32 / scale))
    }

    /// The toolkit opens the window in its own time, so a short-lived thread waits for it.
    pub(super) fn settle_window() {
        let _ = std::thread::Builder::new().name("awui-window-icon".to_string()).spawn(|| {
            for _ in 0..400 {
                if let Some(window) = own_window() {
                    dress(window);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }

    fn own_window() -> Option<HWND> {
        unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> i32 {
            let mut process = 0;
            let mut class = [0u16; 32];
            // SAFETY: `window` is live during the enumeration, `class` is as long as it says, and `found` is the caller's own variable.
            unsafe {
                GetWindowThreadProcessId(window, &mut process);
                let named = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
                // By class: the toolkit's message window is titled and counts as visible too.
                let ours = process == GetCurrentProcessId() && IsWindowVisible(window) != 0 && String::from_utf16_lossy(&class[..named]) == "RuneWindow";
                if ours { *(found as *mut HWND) = window; }
                i32::from(!ours)
            }
        }
        let mut found: HWND = std::ptr::null_mut();
        // SAFETY: the callback runs only inside this call, while `found` is alive.
        unsafe { EnumWindows(Some(visit), &raw mut found as LPARAM) };
        (!found.is_null()).then_some(found)
    }

    fn dress(window: HWND) {
        // SAFETY: the window belongs to this process; the icon is resource 1 of this program (build.rs) and is never freed.
        unsafe {
            let program = GetModuleHandleW(std::ptr::null());
            for (slot, kind, metric) in [(GCLP_HICON, ICON_BIG, SM_CXICON), (GCLP_HICONSM, ICON_SMALL, SM_CXSMICON)] {
                let side = GetSystemMetrics(metric);
                let icon = LoadImageW(program, 1 as *const u16, IMAGE_ICON, side, side, 0);
                if icon.is_null() { continue; }
                // On the class, because closing to the tray drops the window and the next one should have it too; on this
                // window, because its title bar is already drawn.
                SetClassLongPtrW(window, slot, icon as isize);
                SendMessageW(window, WM_SETICON, kind as usize, icon as isize);
            }
            let mut at = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut monitor: MONITORINFO = std::mem::zeroed();
            monitor.cbSize = size_of::<MONITORINFO>() as u32;
            if IsZoomed(window) != 0 || GetWindowRect(window, &mut at) == 0 || GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor) == 0 { return; }
            let room = monitor.rcWork;
            let (x, y) = (super::on_screen(at.left, at.right - at.left, (room.left, room.right)), super::on_screen(at.top, at.bottom - at.top, (room.top, room.bottom)));
            if (x, y) != (at.left, at.top) { SetWindowPos(window, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
        }
    }

    pub(super) fn utc_offset_secs() -> i64 {
        // SAFETY: an all-zero value is valid, and the call fills it.
        let mut zone: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
        let season = match unsafe { GetTimeZoneInformation(&mut zone) } {
            1 => zone.StandardBias,
            2 => zone.DaylightBias,
            0 => 0,
            _ => return 0,
        };
        // The bias is what is added to local time to get UTC, in minutes.
        -i64::from(zone.Bias + season) * 60
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_opens_no_larger_than_the_screen() {
        assert_eq!(fitting((1280.0, 800.0), (1920.0, 1040.0)), (1280.0, 800.0));
        assert_eq!(fitting((1280.0, 800.0), (1280.0, 752.0)), (1248.0, 688.0));
        assert_eq!(fitting((1280.0, 800.0), (300.0, 200.0)), (480.0, 360.0));
    }

    #[test]
    fn a_window_past_an_edge_moves_back_onto_the_screen() {
        assert_eq!(on_screen(104, 1264, (0, 1280)), 16);
        assert_eq!(on_screen(10, 600, (0, 1280)), 10);
        assert_eq!(on_screen(-40, 600, (0, 1280)), 0);
        assert_eq!(on_screen(50, 2000, (0, 1280)), 0);
    }

    #[test]
    fn an_offset_reads_both_ways() {
        assert_eq!(parse_offset("+0530"), Some(19_800));
        assert_eq!(parse_offset("-0330"), Some(-12_600));
        assert_eq!(parse_offset("UTC"), None);
        assert_eq!(parse_offset(""), None);
    }
}
