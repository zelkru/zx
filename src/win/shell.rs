//! Installed apps, icons, and opening things.

use super::paint::bitmap_info;
use super::{Event, notify, wide};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, PCWSTR, PWSTR, Result};

/// The file a Start menu shortcut points to.
const LINK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};

#[derive(Debug, Clone)]
pub struct App {
    pub name: String,
    /// The id Windows gives the app, valid under `shell:AppsFolder`.
    pub id: String,
}

impl App {
    pub fn target(&self) -> String {
        format!("shell:AppsFolder\\{}", self.id)
    }
}

pub struct Icon {
    pub key: String,
    pub size: i32,
    /// Width, height and premultiplied BGRA pixels, or `None` when there is no icon.
    pub image: Option<(u32, u32, Vec<u8>)>,
}

enum Job {
    Apps,
    Icon {
        generation: u64,
        key: String,
        path: String,
        size: i32,
    },
}

/// Does the slow shell work on its own thread.
pub struct Shell {
    jobs: Sender<Job>,
}

/// Icons asked for by older searches are skipped.
static GENERATION: AtomicU64 = AtomicU64::new(0);

impl Shell {
    pub fn start() -> Self {
        let (jobs, queue) = channel();
        std::thread::spawn(move || work(&queue));
        Self { jobs }
    }

    pub fn list_apps(&self) {
        let _ = self.jobs.send(Job::Apps);
    }

    pub fn load_icon(&self, generation: u64, key: String, path: String, size: i32) {
        GENERATION.store(generation, Ordering::Relaxed);
        let _ = self.jobs.send(Job::Icon {
            generation,
            key,
            path,
            size,
        });
    }
}

fn work(queue: &Receiver<Job>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    while let Ok(job) = queue.recv() {
        match job {
            Job::Apps => {
                if let Ok(apps) = unsafe { installed_apps() } {
                    notify(Event::Apps(apps));
                }
            }
            Job::Icon {
                generation,
                key,
                path,
                size,
            } => {
                if generation == GENERATION.load(Ordering::Relaxed) {
                    let image = unsafe { load_icon(&path, size) }.ok();
                    notify(Event::Icon(Icon { key, size, image }));
                }
            }
        }
    }
}

/// Lists the same apps as the Start menu, desktop and Store alike.
unsafe fn installed_apps() -> Result<Vec<App>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        let mut apps = Vec::new();
        loop {
            let mut next = [None];
            if items.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(item)] = next else { break };
            let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(|s| take_string(s));
            let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(|s| take_string(s));
            if let (Ok(name), Ok(id)) = (name, id) {
                apps.push(App { name, id });
            }
        }
        Ok(apps)
    }
}

unsafe fn take_string(text: PWSTR) -> String {
    unsafe {
        let owned = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const c_void));
        owned
    }
}

unsafe fn load_icon(path: &str, size: i32) -> Result<(u32, u32, Vec<u8>)> {
    let path = wide(path);
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>)?;
        let bitmap = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
        let mut header = BITMAP::default();
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut header).cast()),
        );
        let (width, height) = (header.bmWidth, header.bmHeight.abs());
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let mut info = bitmap_info(width, height);
        let dc = CreateCompatibleDC(None);
        GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        // Old icons carry no transparency and would come out invisible.
        if pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        }
        Ok((width as u32, height as u32, pixels))
    }
}

/// Opens a file, folder, app or address. Runs on its own thread because Windows may take a while.
pub fn open(target: String, as_admin: bool) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = execute(&target, None, as_admin);
    });
}

pub fn open_text_file(path: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if execute(&path, None, false).is_err() {
            let _ = execute("notepad.exe", Some(&path), false);
        }
    });
}

unsafe fn execute(target: &str, argument: Option<&str>, as_admin: bool) -> Result<()> {
    let file = wide(target);
    let argument = argument.map(|a| wide(&format!("\"{a}\"")));
    let verb = wide("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: if as_admin {
            PCWSTR(verb.as_ptr())
        } else {
            PCWSTR::null()
        },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: argument.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

/// Opens the folder that holds a file or an app, with it selected.
pub fn reveal(target: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = select_in_folder(&target);
    });
}

unsafe fn select_in_folder(target: &str) -> Result<()> {
    let name = wide(target);
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None::<&IBindCtx>)?;
        let path = match item.GetString(&LINK_TARGET) {
            Ok(path) if target.starts_with("shell:") => wide(&take_string(path)),
            _ => name,
        };
        let mut list = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(path.as_ptr()), None::<&IBindCtx>, &mut list, 0, None)?;
        let result = SHOpenFolderAndSelectItems(list, None, 0);
        ILFree(Some(list));
        result
    }
}
