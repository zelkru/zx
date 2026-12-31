//! The global hotkey. Windows keeps Win+S for itself, so a low-level keyboard hook
//! takes the key before the system sees it.

use crate::config::Hotkey;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The hotkey packed as `win ctrl alt shift key`, so the hook reads it without a lock.
static HOTKEY: AtomicU32 = AtomicU32::new(0);
/// The key we took and that is still down, or 0.
static HELD: AtomicU32 = AtomicU32::new(0);
/// The next combination becomes the hotkey instead of acting.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// Marks our own input, so the hook lets it through.
const OURS: usize = 0x7a78;
/// A key code with no meaning. See `tap_dummy_key`.
const DUMMY: VIRTUAL_KEY = VIRTUAL_KEY(0xe8);

fn pack(h: Hotkey) -> u32 {
    let bits = [h.win, h.ctrl, h.alt, h.shift]
        .iter()
        .fold(0, |n, &on| n << 1 | u32::from(on));
    bits << 8 | u32::from(h.key)
}

pub fn set(hotkey: Hotkey) {
    HOTKEY.store(pack(hotkey), Ordering::Relaxed);
}

/// Sends the next combination as `Event::Recorded`, until turned off.
pub fn record(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

/// Installs the hook on its own thread, so a busy interface never delays typing.
pub fn start() {
    std::thread::spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).is_err() {
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
    });
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if info.dwExtraInfo != OURS && takes(info.vkCode, down) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

/// Decides whether a key event belongs to the hotkey.
unsafe fn takes(key: u32, down: bool) -> bool {
    if !down {
        return HELD
            .compare_exchange(key, 0, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok();
    }
    if HELD.load(Ordering::Relaxed) == key {
        return true;
    }
    let hotkey = HOTKEY.load(Ordering::Relaxed);
    let recording = RECORDING.load(Ordering::Relaxed) && !is_modifier(key) && key != u32::from(VK_ESCAPE.0);
    if !recording && key != hotkey & 0xff {
        return false;
    }
    let is_down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(k.0)) < 0 };
    let now = Hotkey {
        win: is_down(VK_LWIN) || is_down(VK_RWIN),
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
        key: key as u8,
    };
    if !recording && pack(now) != hotkey {
        return false;
    }
    HELD.store(key, Ordering::Relaxed);
    tap_dummy_key();
    super::notify(if recording {
        super::Event::Recorded(now)
    } else {
        super::Event::Toggle
    });
    true
}

fn is_modifier(key: u32) -> bool {
    // Shift, Ctrl and Alt, then both Win keys, then the left and right versions.
    matches!(key, 0x10..=0x12 | 0x5b | 0x5c | 0xa0..=0xa5)
}

/// Presses a key that does nothing. Without it, releasing Win would open the Start menu.
/// It also makes zx the last process to send input, which lets it take the focus.
pub fn tap_dummy_key() {
    let input = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: DUMMY,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OURS,
            },
        },
    };
    unsafe {
        SendInput(
            &[input(KEYBD_EVENT_FLAGS(0)), input(KEYEVENTF_KEYUP)],
            size_of::<INPUT>() as i32,
        );
    }
}
