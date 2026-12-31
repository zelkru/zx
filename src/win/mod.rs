//! Everything that talks to Windows.

mod files;
mod hook;
mod paint;
mod shell;
mod tray;
mod ui;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HGLOBAL, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, FindWindowW, PostMessageW, WM_APP};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("zx-launcher");
/// Events are waiting in the inbox.
const WM_INBOX: u32 = WM_APP + 1;
/// Another zx.exe was started and asks this one to open.
const WM_OPEN: u32 = WM_APP + 2;
/// The window lost the focus.
const WM_LOST_FOCUS: u32 = WM_APP + 3;
/// Mouse activity on the tray icon.
const WM_TRAY: u32 = WM_APP + 4;

/// What background threads tell the interface.
enum Event {
    Toggle,
    Apps(Vec<shell::App>),
    Icon(shell::Icon),
    Files {
        generation: u64,
        hits: Vec<crate::index::Hit>,
    },
    IndexChanged,
}

static INBOX: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Hands an event to the interface thread.
fn notify(event: Event) {
    INBOX.lock().unwrap().push(event);
    let hwnd = HWND(WINDOW.load(Ordering::Acquire) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_INBOX, WPARAM(0), LPARAM(0));
    }
}

pub fn run() {
    let background = std::env::args().any(|a| a == "--background");
    unsafe {
        let name = wide(&instance_name());
        let _mutex = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(hwnd) = FindWindowW(CLASS, PCWSTR(name.as_ptr())) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(hwnd), WM_OPEN, WPARAM(0), LPARAM(0));
            }
            return;
        }
        if let Err(error) = ui::run(background) {
            ui::fatal(&error.to_string());
        }
    }
}

/// One zx runs per data folder, so a copy with its own `ZX_DATA` can run next to it.
fn instance_name() -> String {
    format!("zx {}", data_dir().display()).replace('\\', "/")
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// The folder for the index and usage data.
fn data_dir() -> PathBuf {
    let base = std::env::var_os("ZX_DATA").map(PathBuf::from);
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("zx"))
}

const CF_UNICODETEXT: u32 = 13;

fn copy_text(hwnd: HWND, text: &str) {
    let data = wide(text);
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
                let _ = GlobalUnlock(memory);
                let _ = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

fn paste_text(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
            let memory = HGLOBAL(handle.0);
            let source = GlobalLock(memory).cast::<u16>();
            if source.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(source, GlobalSize(memory) / 2);
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end.min(4096)]);
            let _ = GlobalUnlock(memory);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}
