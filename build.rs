// Embeds the app icon and version info into the Windows exe (Explorer, taskbar, Task Manager).
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "clippy screenshot tool");
        res.set("ProductName", "clippy");
        if let Err(e) = res.compile() {
            // A missing resource compiler must not break `cargo build`; the exe just has no icon.
            println!("cargo:warning=could not embed icon: {e}");
        }
    }
}
