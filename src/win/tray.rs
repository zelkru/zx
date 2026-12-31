//! The tray icon, its menu, and starting with Windows.

use super::{WM_TRAY, wide};
use std::ffi::c_void;
use std::mem::size_of;
use windows::Win32::Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, POINT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCSTR, PCWSTR, w};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Open = 1,
    Hotkey,
    Config,
    Reindex,
    Autostart,
    Updates,
    Quit,
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

pub fn add(hwnd: HWND, hotkey: &str) {
    let mut icon = data(hwnd);
    icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    icon.uCallbackMessage = WM_TRAY;
    for (to, from) in icon
        .szTip
        .iter_mut()
        .zip(wide(&format!("zx {VERSION} ({hotkey})")).into_iter().take(127))
    {
        *to = from;
    }
    unsafe {
        let module = GetModuleHandleW(None).map(HINSTANCE::from).ok();
        let (width, height) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        // The build script embeds the icon with id 1.
        if let Ok(image) = LoadImageW(
            module,
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            width,
            height,
            LR_SHARED,
        ) {
            icon.hIcon = HICON(image.0);
        }
        if !Shell_NotifyIconW(NIM_ADD, &icon).as_bool() {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &icon);
        }
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

/// Shows the menu and waits for a choice.
pub fn menu(hwnd: HWND, files: usize, hotkey: &str) -> Option<Command> {
    use Command::*;
    let count = format!("rebuild index ({files} files)");
    let change = format!("change hotkey ({hotkey})");
    let started = if autostart() { MF_CHECKED } else { MF_UNCHECKED };
    let items = [
        (Open, "open", MF_STRING),
        (Hotkey, change.as_str(), MF_STRING),
        (Config, "edit config", MF_STRING),
        (Reindex, count.as_str(), MF_STRING),
        (Autostart, "start with windows", started),
        (Updates, "check for updates", MF_STRING),
        (Quit, "quit", MF_STRING),
    ];
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let version = wide(&format!("zx {VERSION}"));
        let _ = AppendMenuW(menu, MF_GRAYED, 0, PCWSTR(version.as_ptr()));
        for (command, label, flags) in items {
            if matches!(command, Open | Updates) {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let _ = AppendMenuW(menu, flags, command as usize, PCWSTR(wide(label).as_ptr()));
        }
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Windows only closes the menu on an outside click when its owner has the focus.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None).0;
        let _ = DestroyMenu(menu);
        items.iter().map(|i| i.0).find(|c| *c as i32 == chosen)
    }
}

/// Lets menus follow the dark mode of Windows. The function has no name, only a number,
/// so a Windows version without it simply keeps light menus.
pub fn allow_dark_menus() {
    unsafe {
        let Ok(theme) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(set_mode) = GetProcAddress(theme, PCSTR(std::ptr::without_provenance(135))) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(1);
        }
    }
}

fn command_line() -> Option<String> {
    Some(format!("\"{}\" --background", std::env::current_exe().ok()?.display()))
}

pub fn autostart() -> bool {
    autostart_line().is_some()
}

/// The command Windows runs at startup, if zx is there.
fn autostart_line() -> Option<String> {
    let mut line = [0u16; 1024];
    let mut size = size_of_val(&line) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("zx"),
            RRF_RT_REG_SZ,
            None,
            Some(line.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    // The size counts the zero at the end.
    let len = (size as usize / 2).saturating_sub(1);
    (found == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&line[..len]))
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("zx"));
        } else if let Some(line) = command_line() {
            let line = wide(&line);
            let bytes = (line.len() * 2) as u32;
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                w!("zx"),
                REG_SZ.0,
                Some(line.as_ptr() as *const c_void),
                bytes,
            );
        }
    }
}

/// Points the startup entry at this exe when the one it names is gone, as after moving zx.
/// Another copy that still exists keeps it.
pub fn update_autostart() {
    let Some(line) = autostart_line() else { return };
    let exe = line.split('"').nth(1).unwrap_or(&line);
    if !std::path::Path::new(exe).exists() {
        set_autostart(true);
    }
}
