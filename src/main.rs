#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    zx::win::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("zx only runs on Windows");
}
