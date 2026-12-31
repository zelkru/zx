//! Keeps the file index current and answers searches, all off the interface thread.

use super::{Event, data_dir, notify, wide};
use crate::index::{Exclude, Index};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows::Win32::System::SystemServices::HEAP_OPTIMIZE_RESOURCES_INFORMATION;
use windows::core::PCWSTR;

const RESULTS: usize = 50;
/// With this many changed folders waiting, update without waiting for zx to open.
const MANY_CHANGES: usize = 512;
/// Above this, a full scan is cheaper than following each change.
const TOO_MANY_CHANGES: usize = 4096;
const DRIVE_FIXED: u32 = 3;

#[derive(Default)]
struct Shared {
    index: RwLock<Index>,
    /// Folders with changes that are not in the index yet.
    dirty: Mutex<HashSet<String>>,
    /// Changes were lost, so only a full scan can be trusted.
    stale: AtomicBool,
    exclude: RwLock<Exclude>,
    /// The newest search. Older ones stop when they notice.
    wanted: AtomicU64,
}

/// In order of importance: when several wait, the last one here wins.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Task {
    Rest,
    Refresh,
    Scan,
}

pub struct Files {
    shared: Arc<Shared>,
    tasks: Sender<Task>,
    searches: Sender<(u64, String)>,
}

impl Files {
    pub fn start(exclude: &[String], background: bool) -> Self {
        let shared = Arc::new(Shared {
            exclude: RwLock::new(Exclude::new(exclude)),
            ..Shared::default()
        });
        let (tasks, task_queue) = channel();
        let (searches, search_queue) = channel();
        for root in drives() {
            let (shared, tasks) = (shared.clone(), tasks.clone());
            std::thread::spawn(move || watch(&root, &shared, &tasks));
        }
        let state = shared.clone();
        std::thread::spawn(move || maintain(&state, &task_queue, background));
        let state = shared.clone();
        std::thread::spawn(move || answer(&state, &search_queue));
        Self {
            shared,
            tasks,
            searches,
        }
    }

    pub fn search(&self, generation: u64, text: &str) {
        self.shared.wanted.store(generation, Ordering::Relaxed);
        let _ = self.searches.send((generation, text.to_owned()));
    }

    /// Applies pending changes. Called when zx opens, so an idle zx does no work.
    pub fn refresh(&self) {
        let _ = self.tasks.send(Task::Refresh);
    }

    /// Frees what searching used. Called when zx closes.
    pub fn rest(&self) {
        let _ = self.tasks.send(Task::Rest);
    }

    pub fn scan(&self) {
        let _ = self.tasks.send(Task::Scan);
    }

    pub fn set_exclude(&self, rules: &[String]) {
        *self.shared.exclude.write().unwrap() = Exclude::new(rules);
        self.scan();
    }

    pub fn count(&self) -> usize {
        self.shared.index.try_read().map_or(0, |i| i.len())
    }

    pub fn is_ready(&self) -> bool {
        self.shared.index.try_read().is_ok_and(|i| !i.is_empty())
    }
}

fn drives() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|root| unsafe { GetDriveTypeW(PCWSTR(wide(root).as_ptr())) } == DRIVE_FIXED)
        .collect()
}

fn maintain(shared: &Shared, tasks: &Receiver<Task>, background: bool) {
    let file = data_dir().join("index.bin");
    if let Some(saved) = Index::load(&file) {
        *shared.index.write().unwrap() = saved;
        if background {
            // Started with Windows: let everything else load first.
            std::thread::sleep(Duration::from_secs(20));
        }
    }
    let mut task = Task::Scan;
    loop {
        let changed = match task {
            Task::Rest => {
                release_memory();
                false
            }
            Task::Refresh if !shared.stale.load(Ordering::Acquire) => {
                let dirty = std::mem::take(&mut *shared.dirty.lock().unwrap());
                let exclude = shared.exclude.read().unwrap().clone();
                !dirty.is_empty() && shared.index.write().unwrap().refresh(&dirty, &exclude)
            }
            _ => {
                shared.stale.store(false, Ordering::Release);
                shared.dirty.lock().unwrap().clear();
                let exclude = shared.exclude.read().unwrap().clone();
                let fresh = Index::scan(&drives(), &exclude);
                let _ = fresh.save(&file);
                *shared.index.write().unwrap() = fresh;
                release_memory();
                true
            }
        };
        if changed {
            notify(Event::IndexChanged);
        }
        let Ok(next) = tasks.recv() else { return };
        task = tasks.try_iter().fold(next, Task::max);
    }
}

/// Gives the memory used by a scan back to Windows, which otherwise stays reserved.
fn release_memory() {
    let options = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: 1, Flags: 0 };
    unsafe {
        let _ = HeapSetInformation(
            None,
            HeapOptimizeResources,
            Some((&raw const options).cast()),
            size_of::<HEAP_OPTIMIZE_RESOURCES_INFORMATION>(),
        );
    }
}

fn answer(shared: &Shared, searches: &Receiver<(u64, String)>) {
    while let Ok(first) = searches.recv() {
        // Only the latest text matters.
        let (generation, text) = searches.try_iter().last().unwrap_or(first);
        let cancelled = || shared.wanted.load(Ordering::Relaxed) != generation;
        let index = shared.index.read().unwrap();
        index.search_in_steps(&text, RESULTS, &cancelled, |hits| {
            notify(Event::Files { generation, hits })
        });
    }
}

/// Collects the folders that change on a drive. Blocks without using the CPU in between.
fn watch(root: &str, shared: &Shared, tasks: &Sender<Task>) {
    let name = wide(root);
    let Ok(handle) = (unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }) else {
        return;
    };
    let mut buffer = vec![0u32; 16 * 1024];
    loop {
        let mut size = 0;
        let result = unsafe {
            ReadDirectoryChangesW(
                handle,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 4) as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                Some(&mut size),
                None,
                None,
            )
        };
        if result.is_err() {
            break;
        }
        if size == 0 {
            shared.stale.store(true, Ordering::Release);
            continue;
        }
        let folders = changed_folders(&buffer, size as usize);
        let exclude = shared.exclude.read().unwrap();
        let mut dirty = shared.dirty.lock().unwrap();
        for folder in folders {
            let path = format!("{root}{folder}");
            if !dirty.contains(&path) && !exclude.covers(&path) {
                dirty.insert(path);
                if dirty.len() == MANY_CHANGES {
                    let _ = tasks.send(Task::Refresh);
                }
            }
        }
        if dirty.len() > TOO_MANY_CHANGES {
            shared.stale.store(true, Ordering::Release);
            dirty.clear();
        }
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
}

/// Reads the parent folder of every change from a buffer of `FILE_NOTIFY_INFORMATION`.
fn changed_folders(buffer: &[u32], size: usize) -> HashSet<String> {
    let mut folders = HashSet::new();
    let mut at = 0;
    // Each record: offset to the next, action, length of the name in bytes, name.
    while at + 12 <= size {
        let next = buffer[at / 4] as usize;
        let bytes = (buffer[at / 4 + 2] as usize).min(size - at - 12);
        let name: Vec<u16> = (0..bytes / 2)
            .map(|i| (buffer[(at + 12 + i * 2) / 4] >> (if i % 2 == 0 { 0 } else { 16 })) as u16)
            .collect();
        let end = name.iter().rposition(|&u| u == u16::from(b'\\')).unwrap_or(0);
        folders.insert(String::from_utf16_lossy(&name[..end]));
        if next == 0 {
            break;
        }
        at += next;
    }
    folders
}
