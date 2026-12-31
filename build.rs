// Embeds the icon, version info and manifest into zx.exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/zx.ico");
    println!("cargo:rerun-if-changed=assets/zx.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/zx.ico");
        res.set_manifest_file("assets/zx.manifest");
        res.set("ProductName", "zx");
        res.set("FileDescription", "zx");
        res.compile().expect("failed to embed the Windows resources");
    }
}
