//! Native Windows versions of features that use KDE or Linux services:
//! color picking, screen capture, keeping awake, media and volume keys,
//! dark mode, the Recycle Bin, locking, system statistics and processes.

use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, WPARAM,
    },
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CLR_INVALID,
        CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
        GetDIBits, GetPixel, ReleaseDC, SRCCOPY, SelectObject,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Power::{
            ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, GetSystemPowerStatus,
            SYSTEM_POWER_STATUS, SetThreadExecutionState,
        },
        Registry::{HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW},
        RemoteDesktop::ProcessIdToSessionId,
        Shutdown::LockWorkStation,
        SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{
            GetCurrentProcessId, GetCurrentThreadId, GetProcessTimes, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_ESCAPE,
            VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
            VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
        },
        Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW},
        WindowsAndMessaging::{
            CallNextHookEx, CopyIcon, GetCursorPos, GetMessageW, GetSystemMetrics, HC_ACTION,
            HWND_BROADCAST, IDC_CROSS, KBDLLHOOKSTRUCT, LoadCursorW, MSG, OCR_NORMAL,
            PostThreadMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN, SMTO_ABORTIFHUNG, SPI_SETCURSORS, SendMessageTimeoutW,
            SetSystemCursor, SetWindowsHookExW, SystemParametersInfoW, UnhookWindowsHookEx,
            WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_QUIT,
            WM_RBUTTONDOWN, WM_SETTINGCHANGE, WM_SYSKEYDOWN,
        },
    },
};

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

// ---------------------------------------------------------------- color picker

static PICK_THREAD: AtomicIsize = AtomicIsize::new(0);
static PICK_RESULT: Mutex<Option<Option<(i32, i32)>>> = Mutex::new(None);
static PICK_SWALLOW_UP: AtomicBool = AtomicBool::new(false);

fn finish_pick(result: Option<(i32, i32)>) {
    let mut slot = PICK_RESULT.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(result);
        let thread = PICK_THREAD.load(Ordering::SeqCst) as u32;
        unsafe {
            PostThreadMessageW(thread, WM_QUIT, 0, 0);
        }
    }
}

unsafe extern "system" fn pick_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        match message as u32 {
            WM_LBUTTONDOWN => {
                let mut point = POINT { x: 0, y: 0 };
                unsafe { GetCursorPos(&mut point) };
                PICK_SWALLOW_UP.store(true, Ordering::SeqCst);
                finish_pick(Some((point.x, point.y)));
                return 1;
            }
            WM_LBUTTONUP if PICK_SWALLOW_UP.swap(false, Ordering::SeqCst) => return 1,
            WM_RBUTTONDOWN => {
                finish_pick(None);
                return 1;
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, data) }
}

unsafe extern "system" fn pick_keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let key = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        if key.vkCode == u32::from(VK_ESCAPE) {
            finish_pick(None);
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, data) }
}

/// Waits for one click anywhere on screen and reads that pixel. The cursor
/// becomes a crosshair until then; Escape or a right click cancels and the
/// picker gives up after 60 seconds. Returns `#RRGGBB`, or None when cancelled.
pub fn pick_color() -> mpsc::Receiver<Result<Option<String>, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        *PICK_RESULT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        PICK_SWALLOW_UP.store(false, Ordering::SeqCst);
        PICK_THREAD.store(unsafe { GetCurrentThreadId() } as isize, Ordering::SeqCst);
        let mouse =
            unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(pick_mouse), std::ptr::null_mut(), 0) };
        let keyboard = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(pick_keyboard), std::ptr::null_mut(), 0)
        };
        if mouse.is_null() || keyboard.is_null() {
            unsafe {
                UnhookWindowsHookEx(mouse);
                UnhookWindowsHookEx(keyboard);
            }
            let _ = tx.send(Err(
                "Windows did not allow the color picker to watch clicks".into(),
            ));
            return;
        }
        // A crosshair shows that the next click picks a color.
        let crosshair = unsafe { CopyIcon(LoadCursorW(std::ptr::null_mut(), IDC_CROSS)) };
        let cursor_changed =
            !crosshair.is_null() && unsafe { SetSystemCursor(crosshair, OCR_NORMAL) } != 0;
        let thread = PICK_THREAD.load(Ordering::SeqCst) as u32;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(60));
            if PICK_THREAD.load(Ordering::SeqCst) as u32 == thread {
                finish_pick(None);
            }
        });
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {}
        unsafe {
            UnhookWindowsHookEx(mouse);
            UnhookWindowsHookEx(keyboard);
            if cursor_changed {
                // Reloads the user's own cursor scheme.
                SystemParametersInfoW(SPI_SETCURSORS, 0, std::ptr::null_mut(), 0);
            }
        }
        PICK_THREAD.store(0, Ordering::SeqCst);
        let point = PICK_RESULT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .flatten();
        let result = match point {
            None => Ok(None),
            Some((x, y)) => {
                let screen = unsafe { GetDC(std::ptr::null_mut()) };
                let color = unsafe { GetPixel(screen, x, y) };
                unsafe { ReleaseDC(std::ptr::null_mut(), screen) };
                if color == CLR_INVALID {
                    Err("Could not read the color under the pointer".into())
                } else {
                    Ok(Some(format!(
                        "#{:02X}{:02X}{:02X}",
                        color & 0xff,
                        (color >> 8) & 0xff,
                        (color >> 16) & 0xff
                    )))
                }
            }
        };
        let _ = tx.send(result);
    });
    rx
}

// -------------------------------------------------------------- screen capture

/// Captures every monitor as one RGBA image: (width, height, pixels).
pub fn capture_screen() -> Result<(i32, i32, Vec<u8>), String> {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 0 || height <= 0 {
            return Err("No screen to capture".into());
        }
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let previous = SelectObject(memory, bitmap);
        let copied = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            screen,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        ) != 0;
        SelectObject(memory, previous);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let rows = if copied {
            GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        if rows != height {
            return Err("Windows did not allow the screen to be captured".into());
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2); // BGRA -> RGBA
            pixel[3] = 255;
        }
        Ok((width, height, pixels))
    }
}

/// Input a person would give, used by the Windows tests.
pub mod test_input {
    use super::*;
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{
            INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN,
            MOUSEEVENTF_RIGHTUP, MOUSEINPUT,
        },
        WindowsAndMessaging::SetCursorPos,
    };

    fn mouse(down: u32, up: u32) {
        let event = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let inputs = [event(down), event(up)];
        unsafe {
            SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        }
    }
    pub fn click() {
        mouse(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP);
    }
    pub fn right_click() {
        mouse(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP);
    }
    pub fn escape() {
        let _ = press(VK_ESCAPE);
    }
    /// Moves the pointer to the middle of the primary screen.
    pub fn center_pointer() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SM_CXSCREEN, SM_CYSCREEN};
        unsafe {
            SetCursorPos(
                GetSystemMetrics(SM_CXSCREEN) / 2,
                GetSystemMetrics(SM_CYSCREEN) / 2,
            );
        }
    }
}

// ------------------------------------------------------------------ keep awake

static AWAKE_HOLDERS: Mutex<u32> = Mutex::new(0);

/// Keeps the display and computer awake while any holder exists.
pub fn keep_awake(enable: bool) -> Result<(), String> {
    let mut holders = AWAKE_HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
    if enable {
        *holders += 1;
    } else {
        *holders = holders.saturating_sub(1);
    }
    let flags = if *holders > 0 {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    if unsafe { SetThreadExecutionState(flags) } == 0 {
        return Err("Windows refused the keep-awake request".into());
    }
    Ok(())
}

// --------------------------------------------------------------- media & volume

fn press(key: u16) -> Result<(), String> {
    let event = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [event(0), event(KEYEVENTF_KEYUP)];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err("Windows blocked the key press".into())
    }
}

pub fn volume(change: &str) -> Result<(), String> {
    match change {
        "up" => press(VK_VOLUME_UP),
        "down" => press(VK_VOLUME_DOWN),
        _ => press(VK_VOLUME_MUTE),
    }
}

/// Sends a media key, which Windows routes to the current media app.
pub fn media(command: &str) -> Result<(), String> {
    press(match command {
        "next" => VK_MEDIA_NEXT_TRACK,
        "previous" => VK_MEDIA_PREV_TRACK,
        "stop" => VK_MEDIA_STOP,
        _ => VK_MEDIA_PLAY_PAUSE,
    })
}

// ---------------------------------------------------------- desktop settings

const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

fn read_dword(key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let mut value = 0u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

fn write_dword(key: &str, name: &str, value: u32) -> Result<(), String> {
    let (key, name) = (wide(key), wide(name));
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_DWORD,
            (&value as *const u32).cast(),
            4,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!(
            "Could not change the Windows theme setting (error {status})"
        ))
    }
}

pub fn dark_mode() -> bool {
    read_dword(PERSONALIZE, "AppsUseLightTheme") == Some(0)
}

/// Switches apps and the taskbar between dark and light. Returns the new state.
pub fn toggle_dark_mode() -> Result<bool, String> {
    let dark = !dark_mode();
    let light = u32::from(!dark);
    write_dword(PERSONALIZE, "AppsUseLightTheme", light)?;
    write_dword(PERSONALIZE, "SystemUsesLightTheme", light)?;
    let area = wide("ImmersiveColorSet");
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            area.as_ptr() as LPARAM,
            SMTO_ABORTIFHUNG,
            2000,
            std::ptr::null_mut(),
        );
    }
    Ok(dark)
}

/// Empties the Recycle Bin. Spotlight has already asked for confirmation.
pub fn empty_recycle_bin() -> Result<(), String> {
    let status = unsafe {
        SHEmptyRecycleBinW(
            std::ptr::null_mut(),
            std::ptr::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    // S_OK, or E_UNEXPECTED when the bin is already empty.
    if status == 0 || status as u32 == 0x8000_FFFF {
        Ok(())
    } else {
        Err("The Recycle Bin was not emptied".into())
    }
}

pub fn set_wallpaper(path: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    };
    let path = wide(path);
    let done = unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            path.as_ptr() as *mut _,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    };
    if done != 0 {
        Ok(())
    } else {
        Err("Windows could not set this image as the wallpaper".into())
    }
}

pub fn lock() -> Result<(), String> {
    if unsafe { LockWorkStation() } != 0 {
        Ok(())
    } else {
        Err("Windows could not lock the screen".into())
    }
}

// -------------------------------------------------------------------- statistics

/// (total, available) physical memory in bytes.
pub fn memory() -> Result<(u64, u64), String> {
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err("Could not read memory usage".into());
    }
    Ok((status.ullTotalPhys, status.ullAvailPhys))
}

pub fn uptime_seconds() -> u64 {
    (unsafe { GetTickCount64() }) / 1000
}

/// Battery percent and whether it is charging, or None without a battery.
pub fn battery() -> Option<(u8, bool)> {
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0
        || status.BatteryFlag & 128 != 0 // no system battery
        || status.BatteryFlag == 255
        || status.BatteryLifePercent > 100
    {
        return None;
    }
    Some((status.BatteryLifePercent, status.ACLineStatus == 1))
}

// --------------------------------------------------------------------- processes

/// When the process started, used to make sure a PID was not reused.
pub fn process_identity(pid: u32) -> Result<u64, String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Err("Process has already exited".into());
        }
        let identity = creation_time(handle);
        CloseHandle(handle);
        identity
    }
}

unsafe fn creation_time(handle: HANDLE) -> Result<u64, String> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    if unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Err("Could not identify process".into());
    }
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// Processes in the current user's desktop session, as (pid, executable name).
pub fn processes() -> Result<Vec<(u32, String)>, String> {
    let own = unsafe { GetCurrentProcessId() };
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(own, &mut session) };
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err("Could not list processes".into());
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut found = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while more {
        let pid = entry.th32ProcessID;
        let mut process_session = u32::MAX;
        unsafe { ProcessIdToSessionId(pid, &mut process_session) };
        if pid > 4 && pid != own && process_session == session {
            let length = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            found.push((pid, String::from_utf16_lossy(&entry.szExeFile[..length])));
        }
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    Ok(found)
}

/// Ends a process after checking it is still the same one. `force` ends it
/// at once; otherwise it is asked to close like clicking its close button.
pub fn terminate(pid: u32, started: u64, force: bool) -> Result<(), String> {
    if process_identity(pid)? != started {
        return Err("Process changed or exited; search again".into());
    }
    if !force {
        let status = crate::compat::no_window(
            std::process::Command::new("taskkill").args(["/PID", &pid.to_string()]),
        )
        .status()
        .map_err(|e| e.to_string())?;
        return if status.success() {
            Ok(())
        } else {
            Err("The process did not accept a close request · use Force quit".into())
        };
    }
    unsafe {
        let handle = OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        );
        if handle.is_null() {
            return Err("Only your own processes can be ended".into());
        }
        let same = creation_time(handle).is_ok_and(|s| s == started);
        let ended = same && TerminateProcess(handle, 1) != 0;
        CloseHandle(handle);
        if ended {
            Ok(())
        } else {
            Err("Process exited or could not be ended; search again".into())
        }
    }
}

// ----------------------------------------------------------------- app windows

/// Top-level app windows: switching, closing and saving layouts.
pub mod windows {
    use crate::windowing::{Placement, Window};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect},
        },
        System::Threading::{
            AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{
            BringWindowToTop, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
            GetWindowPlacement, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
            IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SW_RESTORE,
            SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL, SetForegroundWindow,
            SetWindowPlacement, ShowWindow, WINDOWPLACEMENT, WM_CLOSE, WS_EX_TOOLWINDOW,
        },
    };

    fn handle(id: &str) -> Result<HWND, String> {
        let value = usize::from_str_radix(id, 16).map_err(|_| "Invalid window identity")?;
        let hwnd = value as HWND;
        if value == 0 || unsafe { IsWindow(hwnd) } == 0 {
            return Err("That window has closed · search again".into());
        }
        Ok(hwnd)
    }

    fn title(hwnd: HWND) -> String {
        let length = unsafe { GetWindowTextLengthW(hwnd) };
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }

    fn pid(hwnd: HWND) -> u32 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        pid
    }

    /// The program name without ".exe", such as "chrome" or "Code".
    fn app(pid: u32) -> String {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return String::new();
            }
            let mut buffer = [0u16; 1024];
            let mut size = buffer.len() as u32;
            let ok = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut size,
            ) != 0;
            CloseHandle(process);
            if !ok {
                return String::new();
            }
            let path = String::from_utf16_lossy(&buffer[..size as usize]);
            std::path::Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    }

    /// Windows a person would see in Alt+Tab.
    fn app_window(hwnd: HWND) -> bool {
        unsafe {
            let mut cloaked = 0u32;
            let hidden_by_shell = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                4,
            ) == 0
                && cloaked != 0;
            IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
                && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
                && !hidden_by_shell
                && GetWindowTextLengthW(hwnd) > 0
        }
    }

    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> i32 {
        let list = unsafe { &mut *(list as *mut Vec<usize>) };
        if app_window(hwnd) {
            list.push(hwnd as usize);
        }
        1
    }

    fn handles() -> Vec<HWND> {
        let mut list: Vec<usize> = Vec::new();
        unsafe { EnumWindows(Some(collect), &mut list as *mut Vec<usize> as LPARAM) };
        let own = std::process::id();
        list.into_iter()
            .map(|h| h as HWND)
            .filter(|&h| pid(h) != own)
            .collect()
    }

    pub fn list() -> Result<Vec<Window>, String> {
        let active = unsafe { GetForegroundWindow() };
        Ok(handles()
            .into_iter()
            .take(200)
            .map(|hwnd| {
                let pid = pid(hwnd);
                Window {
                    id: format!("{:x}", hwnd as usize),
                    title: title(hwnd),
                    app: app(pid),
                    pid,
                    active: hwnd == active,
                    minimized: unsafe { IsIconic(hwnd) } != 0,
                    desktops: Vec::new(),
                }
            })
            .collect())
    }

    pub fn focus(id: &str) -> Result<String, String> {
        let hwnd = handle(id)?;
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            // Windows only lets the app the user last used take the front;
            // a released Alt key counts as input and lifts that lock.
            if SetForegroundWindow(hwnd) == 0 {
                let _ = super::press(windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_MENU);
                if SetForegroundWindow(hwnd) == 0 && !attached_focus(hwnd) {
                    return Err("Windows did not allow switching to that window".into());
                }
            }
        }
        Ok("Switched window".into())
    }

    /// Shares input state with the current front window's thread so the
    /// foreground lock treats this call as coming from that app.
    unsafe fn attached_focus(hwnd: HWND) -> bool {
        unsafe {
            let front = GetForegroundWindow();
            let theirs = GetWindowThreadProcessId(front, std::ptr::null_mut());
            let ours = GetCurrentThreadId();
            let attached = theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, 1) != 0;
            BringWindowToTop(hwnd);
            let done = SetForegroundWindow(hwnd) != 0;
            if attached {
                AttachThreadInput(ours, theirs, 0);
            }
            done || GetForegroundWindow() == hwnd
        }
    }

    /// Asks one window, or every window of its app, to close normally.
    pub fn close(id: &str, expected_pid: u32, all: bool) -> Result<String, String> {
        let hwnd = handle(id)?;
        let owner = pid(hwnd);
        if expected_pid != 0 && owner != expected_pid {
            return Err("That window changed · search again".into());
        }
        let targets: Vec<HWND> = if all {
            handles().into_iter().filter(|&h| pid(h) == owner).collect()
        } else {
            vec![hwnd]
        };
        let mut count = 0;
        for target in targets {
            if unsafe { PostMessageW(target, WM_CLOSE, 0, 0) } != 0 {
                count += 1;
            }
        }
        Ok(format!("Requested a normal close for {count} window(s)"))
    }

    fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
        let mut value: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        value.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        (unsafe { GetWindowPlacement(hwnd, &mut value) } != 0).then_some(value)
    }

    pub fn capture_layout() -> Result<Vec<Placement>, String> {
        let placements: Vec<Placement> = handles()
            .into_iter()
            .filter_map(|hwnd| {
                let place = placement(hwnd)?;
                let rect = place.rcNormalPosition;
                let maximized = unsafe { IsZoomed(hwnd) } != 0;
                Some(Placement {
                    id: format!("{:x}", hwnd as usize),
                    app: app(pid(hwnd)),
                    title: title(hwnd),
                    x: f64::from(rect.left),
                    y: f64::from(rect.top),
                    width: f64::from(rect.right - rect.left),
                    height: f64::from(rect.bottom - rect.top),
                    minimized: unsafe { IsIconic(hwnd) } != 0,
                    fullscreen: false,
                    vertical: maximized,
                    horizontal: maximized,
                    desktops: Vec::new(),
                })
            })
            .collect();
        if placements.is_empty() {
            return Err("No application windows to save".into());
        }
        Ok(placements)
    }

    /// Same-session window first, then a unique app + title match, then a
    /// unique app match. Ambiguous and missing windows are skipped.
    pub fn restore_layout(placements: &[Placement]) -> Result<String, String> {
        let open: Vec<(HWND, String, String)> = handles()
            .into_iter()
            .map(|h| (h, app(pid(h)), title(h)))
            .collect();
        let (mut restored, mut missing) = (0, 0);
        let mut used = std::collections::HashSet::new();
        for saved in placements {
            let unique = |matches: Vec<HWND>| (matches.len() == 1).then(|| matches[0]);
            let target = open
                .iter()
                .find(|(h, app, _)| format!("{:x}", *h as usize) == saved.id && *app == saved.app)
                .map(|(h, ..)| *h)
                .or_else(|| {
                    unique(
                        open.iter()
                            .filter(|(h, app, title)| {
                                *app == saved.app
                                    && *title == saved.title
                                    && !used.contains(&(*h as usize))
                            })
                            .map(|(h, ..)| *h)
                            .collect(),
                    )
                })
                .or_else(|| {
                    unique(
                        open.iter()
                            .filter(|(h, app, _)| {
                                *app == saved.app && !used.contains(&(*h as usize))
                            })
                            .map(|(h, ..)| *h)
                            .collect(),
                    )
                });
            let Some(hwnd) = target else {
                missing += 1;
                continue;
            };
            used.insert(hwnd as usize);
            let Some(mut place) = placement(hwnd) else {
                missing += 1;
                continue;
            };
            let rect = RECT {
                left: saved.x as i32,
                top: saved.y as i32,
                right: (saved.x + saved.width) as i32,
                bottom: (saved.y + saved.height) as i32,
            };
            // Keep the window where it is if its saved screen is gone.
            if !unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_null() {
                place.rcNormalPosition = rect;
            }
            place.showCmd = if saved.minimized {
                SW_SHOWMINNOACTIVE as u32
            } else if saved.vertical && saved.horizontal {
                SW_SHOWMAXIMIZED as u32
            } else {
                SW_SHOWNORMAL as u32
            };
            if unsafe { SetWindowPlacement(hwnd, &place) } != 0 {
                restored += 1;
            } else {
                missing += 1;
            }
        }
        Ok(format!("Restored {restored} windows · {missing} missing"))
    }
}
