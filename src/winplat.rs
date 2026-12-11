//! Windows integration: one running copy, a global hotkey, Start Menu apps,
//! ShellExecute opening, login startup and bringing the launcher to the front.

use gtk::prelude::*;
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::mpsc,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
    System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
        WaitForMultipleObjects,
    },
    UI::{
        Input::KeyboardAndMouse::{MOD_ALT, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, VK_SPACE},
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            GetMessageW, HWND_TOP, MSG, SW_SHOWNORMAL, SWP_NOSIZE, SWP_NOZORDER,
            SetForegroundWindow, SetWindowPos, WM_HOTKEY,
        },
    },
};

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Toggle,
    Quit,
    QuickNote,
}
impl Signal {
    const ALL: [Signal; 3] = [Signal::Toggle, Signal::Quit, Signal::QuickNote];
    fn event_name(self) -> Vec<u16> {
        wide(match self {
            Signal::Toggle => "Local\\SpotlightLauncher.Toggle",
            Signal::Quit => "Local\\SpotlightLauncher.Quit",
            Signal::QuickNote => "Local\\SpotlightLauncher.QuickNote",
        })
    }
}

/// Claims the per-user instance. Returns false when Spotlight already runs.
pub fn claim_instance() -> bool {
    let name = wide("Local\\SpotlightLauncher.Instance");
    // The handle is deliberately kept open for the lifetime of the process.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    !handle.is_null() && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
}

/// Asks the running copy to do something. Returns false when none is running.
pub fn send(signal: Signal) -> bool {
    let name = signal.event_name();
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    !event.is_null() && unsafe { SetEvent(event) } != 0
}

/// Which shortcut opens Spotlight, for help text.
pub static HOTKEY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Starts the hotkey and second-launch listeners of the running copy.
pub fn listen() -> mpsc::Receiver<Signal> {
    let (tx, rx) = mpsc::channel();
    let events: Vec<usize> = Signal::ALL
        .iter()
        .map(|signal| {
            let name = signal.event_name();
            unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) as usize }
        })
        .collect();
    if events.iter().all(|&event| event != 0) {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let handles: Vec<HANDLE> = events.iter().map(|&e| e as HANDLE).collect();
            loop {
                let index = unsafe {
                    WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE)
                }
                .wrapping_sub(WAIT_OBJECT_0) as usize;
                let Some(&signal) = Signal::ALL.get(index) else {
                    break;
                };
                if tx.send(signal).is_err() {
                    break;
                }
            }
        });
    }
    std::thread::spawn(move || {
        // Alt+Space like other Windows launchers; Alt+Shift+Space if taken.
        let choices = [
            (MOD_ALT, "Alt+Space"),
            (MOD_ALT | MOD_SHIFT, "Alt+Shift+Space"),
        ];
        let registered = choices.iter().find(|(modifiers, _)| unsafe {
            RegisterHotKey(
                std::ptr::null_mut(),
                1,
                modifiers | MOD_NOREPEAT,
                u32::from(VK_SPACE),
            ) != 0
        });
        let Some((_, label)) = registered else {
            eprintln!("Spotlight: Alt+Space and Alt+Shift+Space are both taken by other apps");
            return;
        };
        let _ = HOTKEY.set(label);
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
            if message.message == WM_HOTKEY && tx.send(Signal::Toggle).is_err() {
                break;
            }
        }
    });
    rx
}

/// Opens a file, folder or URL with its default Windows handler.
pub fn shell_open(target: &str) -> Result<(), String> {
    let target = match gtk::gio::File::for_uri(target).path() {
        Some(path) if target.starts_with("file:") => path.into_os_string(),
        _ => target.into(),
    };
    let verb = wide("open");
    let file = wide(&target);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result > 32 {
        Ok(())
    } else {
        Err(format!(
            "Windows could not open {} (code {result})",
            Path::new(&target).display()
        ))
    }
}

/// Start Menu shortcuts of the user and of all users, as (name, shortcut).
pub fn start_menu_apps() -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    for (variable, tail) in [
        ("APPDATA", "Microsoft\\Windows\\Start Menu\\Programs"),
        ("ProgramData", "Microsoft\\Windows\\Start Menu\\Programs"),
    ] {
        if let Some(base) = std::env::var_os(variable) {
            roots.push((PathBuf::from(base).join(tail), 0u8));
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    while let Some((dir, depth)) = roots.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 4 {
                    roots.push((path, depth + 1));
                }
                continue;
            }
            let extension = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !matches!(extension.as_str(), "lnk" | "url" | "appref-ms") {
                continue;
            }
            let Some(name) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            let lower = name.to_lowercase();
            if lower.contains("uninstall") || lower == "desktop" || !seen.insert(lower) {
                continue;
            }
            apps.push((name, path));
        }
    }
    apps.sort_by_key(|(name, _)| name.to_lowercase());
    apps
}

/// Turns login startup on or off through the per-user Run key.
pub fn configure_autostart(enabled: bool) -> Result<(), String> {
    let key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let mut command = std::process::Command::new("reg");
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        command.args(["add", key, "/v", "Spotlight", "/t", "REG_SZ", "/f", "/d"]);
        command.arg(format!("\"{}\" --background", exe.display()));
    } else {
        command.args(["delete", key, "/v", "Spotlight", "/f"]);
    }
    let status = crate::compat::no_window(&mut command)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() || !enabled {
        println!(
            "Login autostart {}",
            if enabled { "enabled" } else { "disabled" }
        );
        Ok(())
    } else {
        Err("Could not write the Windows startup entry".into())
    }
}

fn hwnd(window: &gtk::Window) -> Option<*mut std::ffi::c_void> {
    let surface = window.surface()?;
    let surface = surface.downcast_ref::<gdk4_win32::Win32Surface>()?;
    let handle = surface.handle().0;
    (!handle.is_null()).then_some(handle)
}

/// Centres the launcher in the upper part of its monitor and takes focus.
/// Windows only lets the process that received the hotkey steal focus,
/// which is the case here.
pub fn raise(window: &gtk::Window) {
    let Some(handle) = hwnd(window) else {
        return;
    };
    let display = gtk::prelude::WidgetExt::display(window);
    let monitor = window
        .surface()
        .and_then(|surface| display.monitor_at_surface(&surface))
        .or_else(|| {
            display
                .monitors()
                .item(0)
                .and_then(|m| m.downcast::<gtk::gdk::Monitor>().ok())
        });
    if let Some(monitor) = monitor {
        let area = monitor.geometry();
        let scale = monitor.scale_factor().max(1);
        let width = window.width().max(window.default_width());
        let x = (area.x() + (area.width() - width) / 2) * scale;
        let y = (area.y() + area.height() / 5) * scale;
        unsafe {
            SetWindowPos(handle, HWND_TOP, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
        }
    }
    unsafe {
        SetForegroundWindow(handle);
    }
}
